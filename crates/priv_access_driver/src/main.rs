#![feature(rustc_private)]

extern crate rustc_abi;
extern crate rustc_data_structures;
extern crate rustc_driver;
extern crate rustc_hir;
extern crate rustc_interface;
extern crate rustc_middle;
extern crate rustc_span;
extern crate rustc_session;

use rustc_abi::FieldIdx;
use rustc_driver::{Callbacks, run_compiler};
use rustc_interface::{interface, DEFAULT_QUERY_PROVIDERS};
use rustc_middle::mir::{self, ConstValue, Operand, ProjectionElem, Rvalue, StatementKind, TerminatorKind};
use rustc_middle::mir::interpret::Scalar;
use rustc_middle::util::Providers;
use rustc_middle::ty::{self, TyCtxt};
use rustc_session::Session;
use rustc_span::Span;

const ACCESS_FN: &str = "priv_access::__priv_access_placeholder";
const FIELD_PTR_FN: &str = "priv_access::__priv_field_ptr_placeholder";

fn main() {
    let mut args: Vec<String> = std::env::args().collect();
    if args.len() > 1 {
        let rustc = args.remove(1);
        args[0] = rustc;
    }

    let mut callbacks = PrivAccessCallbacks;
    run_compiler(&args, &mut callbacks);
}

struct PrivAccessCallbacks;

impl Callbacks for PrivAccessCallbacks {
    fn config(&mut self, config: &mut interface::Config) {
        config.override_queries = Some(override_queries);
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum PlaceholderKind {
    Access,
    FieldPtr,
}

fn override_queries(_sess: &Session, providers: &mut Providers) {
    providers.mir_built = custom_mir_built;
}

fn custom_mir_built<'tcx>(
    tcx: TyCtxt<'tcx>,
    def_id: rustc_hir::def_id::LocalDefId,
) -> &'tcx rustc_data_structures::steal::Steal<mir::Body<'tcx>> {
    let body = (DEFAULT_QUERY_PROVIDERS.mir_built)(tcx, def_id);
    let mut body = body.steal();
    transform_body(tcx, &mut body);
    tcx.alloc_steal_mir(body)
}

#[derive(Clone)]
struct Rewrite<'tcx> {
    block: mir::BasicBlock,
    source_info: mir::SourceInfo,
    destination: mir::Place<'tcx>,
    rvalue: mir::Rvalue<'tcx>,
    target: mir::BasicBlock,
}

fn transform_body<'tcx>(tcx: TyCtxt<'tcx>, body: &mut mir::Body<'tcx>) {
    let typing_env = ty::TypingEnv::post_analysis(tcx, body.source.def_id());
    let mut rewrites: Vec<Rewrite<'tcx>> = Vec::new();

    for (bb, block) in body.basic_blocks.iter_enumerated() {
        let terminator = block.terminator();

        let (func, args, destination, target) = match &terminator.kind {
            TerminatorKind::Call {
                func,
                args,
                destination,
                target,
                ..
            } => (func, args, destination, target),
            _ => continue,
        };

        let (def_id, substs) = match fn_def_id(tcx, body, func) {
            Some(value) => value,
            None => continue,
        };

        let kind = match tcx.def_path_str(def_id).as_str() {
            ACCESS_FN => PlaceholderKind::Access,
            FIELD_PTR_FN => PlaceholderKind::FieldPtr,
            _ => continue,
        };

        let span = terminator.source_info.span;
        let field_hash = match const_u64_from_substs(tcx, typing_env, substs, span) {
            Some(hash) => hash,
            None => {
                emit_error(tcx, span, "priv_access: expected const u64 field hash");
                continue;
            }
        };

        let parent_ty = substs.type_at(0);
        let (field_idx, field_ty) = match resolve_field(tcx, parent_ty, field_hash, span) {
            Some(value) => value,
            None => continue,
        };

        let base_place = match args.get(0).and_then(|arg| operand_place(&arg.node)) {
            Some(place) => place,
            None => {
                emit_error(tcx, span, "priv_access: base expression must be a place");
                continue;
            }
        };

        let field_place = base_place.project_deeper(
            &[ProjectionElem::Deref, ProjectionElem::Field(field_idx, field_ty)],
            tcx,
        );

        let target_block = match target {
            Some(block) => *block,
            None => {
                emit_error(tcx, span, "priv_access: call has no target");
                continue;
            }
        };

        let rvalue = match kind {
            PlaceholderKind::FieldPtr => {
                let mutability = match base_mutability(tcx, body, &args[0].node) {
                    Some(mutability) => mutability,
                    None => {
                        emit_error(tcx, span, "priv_access: unsupported base mutability");
                        continue;
                    }
                };
                Rvalue::RawPtr(mutability.into(), field_place)
            }
            PlaceholderKind::Access => {
                if !tcx.type_is_copy_modulo_regions(typing_env, field_ty) {
                    emit_error(
                        tcx,
                        span,
                        "priv_access: field type must be Copy for read access",
                    );
                    continue;
                }
                Rvalue::Use(Operand::Copy(field_place))
            }
        };

        rewrites.push(Rewrite {
            block: bb,
            source_info: terminator.source_info,
            destination: destination.clone(),
            rvalue,
            target: target_block,
        });
    }

    if rewrites.is_empty() {
        return;
    }

    let blocks = body.basic_blocks.as_mut();
    for rewrite in rewrites {
        let block = &mut blocks[rewrite.block];
        block.statements.push(mir::Statement::new(
            rewrite.source_info,
            StatementKind::Assign(Box::new((rewrite.destination, rewrite.rvalue))),
        ));
        let terminator = block.terminator_mut();
        terminator.kind = TerminatorKind::Goto { target: rewrite.target };
    }
}

fn fn_def_id<'tcx>(
    tcx: TyCtxt<'tcx>,
    body: &mir::Body<'tcx>,
    func: &Operand<'tcx>,
) -> Option<(rustc_hir::def_id::DefId, ty::GenericArgsRef<'tcx>)> {
    match func.ty(body, tcx).kind() {
        ty::FnDef(def_id, substs) => Some((*def_id, *substs)),
        _ => None,
    }
}

fn const_u64_from_substs<'tcx>(
    tcx: TyCtxt<'tcx>,
    typing_env: ty::TypingEnv<'tcx>,
    substs: ty::GenericArgsRef<'tcx>,
    span: Span,
) -> Option<u64> {
    if substs.len() < 4 {
        return None;
    }
    let konst = substs.const_at(3);
    const_u64_from_const(tcx, typing_env, konst, span)
}

fn const_u64_from_const<'tcx>(
    tcx: TyCtxt<'tcx>,
    typing_env: ty::TypingEnv<'tcx>,
    konst: ty::Const<'tcx>,
    span: Span,
) -> Option<u64> {
    match konst.kind() {
        ty::ConstKind::Value(value) => {
            if !matches!(value.ty.kind(), ty::Uint(ty::UintTy::U64)) {
                return None;
            }
            let bits = value.try_to_bits(tcx, typing_env)?;
            Some(bits as u64)
        }
        ty::ConstKind::Unevaluated(uv) => {
            let uneval = mir::UnevaluatedConst::new(uv.def, uv.args);
            let value = tcx.const_eval_resolve(typing_env, uneval, span).ok()?;
            match value {
                ConstValue::Scalar(scalar) => match scalar {
                    Scalar::Int(int) => Some(int.to_u64()),
                    _ => None,
                },
                _ => None,
            }
        }
        _ => None,
    }
}

fn operand_place<'tcx>(op: &Operand<'tcx>) -> Option<mir::Place<'tcx>> {
    match op {
        Operand::Copy(place) | Operand::Move(place) => Some(place.clone()),
        _ => None,
    }
}

fn base_mutability<'tcx>(
    tcx: TyCtxt<'tcx>,
    body: &mir::Body<'tcx>,
    op: &Operand<'tcx>,
) -> Option<mir::Mutability> {
    let ty = op.ty(body, tcx);
    match ty.kind() {
        ty::Ref(_, _, mutbl) => Some(match mutbl {
            rustc_hir::Mutability::Mut => mir::Mutability::Mut,
            rustc_hir::Mutability::Not => mir::Mutability::Not,
        }),
        ty::RawPtr(_, mutbl) => Some(match mutbl {
            rustc_hir::Mutability::Mut => mir::Mutability::Mut,
            rustc_hir::Mutability::Not => mir::Mutability::Not,
        }),
        _ => None,
    }
}

fn resolve_field<'tcx>(
    tcx: TyCtxt<'tcx>,
    parent_ty: ty::Ty<'tcx>,
    hash: u64,
    span: Span,
) -> Option<(FieldIdx, ty::Ty<'tcx>)> {
    let (adt_def, substs) = match parent_ty.kind() {
        ty::Adt(adt_def, substs) => (adt_def, substs),
        _ => {
            emit_error(tcx, span, "priv_access: TypePath must be a struct type");
            return None;
        }
    };

    if adt_def.is_union() || !adt_def.is_struct() {
        emit_error(tcx, span, "priv_access: TypePath must be a struct type");
        return None;
    }

    let variant = adt_def.non_enum_variant();
    let mut found: Option<(FieldIdx, ty::Ty<'tcx>)> = None;

    for (field_idx, field) in variant.fields.iter_enumerated() {
        let name = field.name.as_str();
        if field_hash(name) == hash {
            if found.is_some() {
                emit_error(tcx, span, "priv_access: field hash collision");
                return None;
            }
            let field_ty = field.ty(tcx, substs);
            found = Some((field_idx, field_ty));
        }
    }

    if found.is_none() {
        emit_error(tcx, span, "priv_access: field not found on TypePath");
    }

    found
}

fn field_hash(s: &str) -> u64 {
    let bytes = s.as_bytes();
    let mut hash: u64 = 0xcbf29ce484222325;
    let mut i = 0;
    while i < bytes.len() {
        hash ^= bytes[i] as u64;
        hash = hash.wrapping_mul(0x100000001b3);
        i += 1;
    }
    hash
}

fn emit_error(tcx: TyCtxt<'_>, span: Span, message: &'static str) {
    tcx.dcx().span_err(span, message);
}
