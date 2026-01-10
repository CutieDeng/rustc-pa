设计文档：PrivAccess / PrivFieldPtr 编译器扩展

1. 背景与动机

在 Rust 中，字段可见性（privacy）限制了外部 crate 对类型私有字段的访问。某些场景（调试、性能剖析、运行时观测、二进制插桩、ABI 研究、sanitizer-like 工具）需要读取标准库类型的内部状态，例如 RefCell<T> 内部 borrow 标志、计数或其他内部字段。

同时，Rust 默认 repr(Rust) 不提供稳定布局承诺；若用“指针运算 + 手写 offset”读取字段，容易因字段重排或布局变化而读错位置并造成严重后果。

因此需要一个受控、显式、危险但可用的机制，在编译器层面：
	•	允许越过 privacy 访问字段（priv_access!）
	•	或直接获取字段指针（priv_field_ptr!），避免手算 offset，并更好地适配布局变化
	•	提供强约束（feature gate + unsafe + 可选的 layout 断言/指纹）降低滥用风险

⸻

2. 目标与非目标

2.1 目标（Goals）
	1.	提供两个能力：

	•	priv_access!(base_expr.field)：忽略字段可见性限制，像普通字段访问一样进行 typeck / borrowck / MIR 生成。
	•	priv_field_ptr!(base_expr, TypePath, field_ident)：返回字段地址（raw pointer），字段可为私有。

	2.	兼顾布局变化：

	•	priv_field_ptr! 不要求稳定布局：编译器按当前真实布局生成取址（GEP/AddrOf），从而天然规避字段重排带来的 offset 失配。
	•	可选提供 layout 指纹断言（priv_layout_assert! 或自动注入）用于 fail-fast。

	3.	安全约束与可审计性：

	•	两者都要求 unsafe 语境（或宏本身强制 unsafe { ... }）。
	•	默认仅 nightly + feature gate。
	•	可配置仅在特定 crate / cfg / profile 生效（例如 debug 或内部构建）。

2.2 非目标（Non-goals）
	•	不保证跨 rustc 版本 / std 版本的稳定 ABI。
	•	不承诺对所有 repr(Rust) 类型的字段名稳定解释（字段重命名/结构变动会导致编译失败或行为变化）。
	•	不提供“修改私有字段并维持不变量”的安全保证；写操作可能破坏类型不变量（例如 RefCell 的 borrow 状态）。

⸻

3. 用户 API 设计（语法与语义）

3.1 feature gate
	•	#![feature(priv_access)]：启用 priv_access!、priv_field_ptr!、可选的 priv_layout_assert!
	•	编译器参数（可选）：-Z priv-access=allow / -Z priv-access=deny 用于全局开关

3.2 宏：priv_access!(expr.field)

用途：以字段访问语义读取/（可选）写入某字段，忽略 privacy。

示例

#![feature(priv_access)]

fn inspect<T>(cell: &std::cell::RefCell<T>) -> i32 {
    // 只读（示例：读取某私有字段）
    unsafe { priv_access!(cell.borrow) }
}

语义
	•	解析 expr.field（仅支持“字段访问”形式；不支持索引/方法调用混合）。
	•	typeck 时字段类型正常推导，借用规则正常工作。
	•	privacy 检查阶段跳过该字段访问的可见性验证（或标记为“特权访问”）。
	•	是否允许赋值：
	•	默认：只允许读取（rvalue），拒绝 priv_access!(x.f) = ...（降低破坏不变量）
	•	可选开关：-Z priv-access-write=allow 允许写，但必须在 unsafe 中

错误行为
	•	字段名不存在：编译错误（与普通字段访问一致）
	•	字段为 union / packed 或涉及未对齐访问：按普通规则产生警告/错误（不额外放宽）
	•	宏参数不是 expr.field：编译错误，提示正确用法

3.3 宏：priv_field_ptr!(base_expr, TypePath, field_ident)

用途：返回字段地址，绕过 privacy，并由编译器按真实布局生成取址，避免手算 offset。

示例

#![feature(priv_access)]
use core::ptr;

unsafe fn borrow_flag_ptr<T>(cell: &std::cell::RefCell<T>) -> *const isize {
    priv_field_ptr!(cell, std::cell::RefCell<T>, borrow).cast()
}

返回类型
	•	返回 *const FieldTy（或 *mut FieldTy，取决于 base_expr 的可变性：&T => const，&mut T => mut）
	•	对 base_expr 的借用与生命周期遵循 Rust 语义（即返回指针不携带借用检查，后果由 unsafe 承担）

语义
	•	要求显式提供 TypePath，用于：
	•	消除推导歧义（尤其是泛型/trait object/别名）
	•	避免错误匹配（同名字段在不同类型中）
	•	编译器在 typeck 后确认：
	•	base_expr 可 coercion 到 &TypePath 或 &mut TypePath
	•	field_ident 属于该类型的某个字段（可能是私有）
	•	MIR/codegen 使用字段投影（field projection）构造地址，不暴露 offset 常量

错误行为
	•	base_expr 类型不匹配 TypePath：编译错误
	•	field_ident 不存在：编译错误
	•	TypePath 未单态化/包含未解析推导：要求用户补充类型参数或显式标注

3.4 可选宏：priv_layout_fingerprint!(TypePath) -> u64 与 priv_layout_assert!(TypePath, expected)

用途：给“依赖 layout 的外部逻辑”提供 fail-fast 机制。
priv_field_ptr! 本身通常不需要，但如果把 fingerprint 记录到外部系统或做兼容性判断，就有用。

⸻

4. 安全模型与约束

4.1 风险等级
	•	priv_access!（读取）风险中等：读到了内部状态但不一定破坏不变量。
	•	priv_access!（写入）风险极高：可能破坏类型不变量，影响安全代码。
	•	priv_field_ptr! 风险中等到高：返回 raw pointer，后续读写完全 unsafe。

4.2 强制约束
	•	两个宏均要求 unsafe：
	•	方案：宏展开为 unsafe { <expr> } 并在安全上下文报错
	•	或：要求调用点处于 unsafe block 内（更贴近 Rust 常规风格）
	•	默认只允许读取，不允许写（除非开启 -Z priv-access-write=allow）

4.3 范围限制（防滥用）

建议提供至少一个限制策略（可组合）：
	1.	crate 白名单：仅允许在 #[cfg(priv_access_internal)] 或特定 crate name 中使用
	2.	profile 限制：仅 debug / test 允许
	3.	路径限制：仅允许访问 std / core / alloc 中的类型（或反之，仅允许访问用户 crate 内标记类型）

⸻

5. 实现方案 A：rustc patch（内置宏 + privacy 跳过标记）

5.1 总体架构
	•	在 rustc_builtin_macros（或对应 builtin macro 注册处）新增两个 builtin macro：
	•	priv_access!
	•	priv_field_ptr!
	•	（可选）priv_layout_fingerprint!、priv_layout_assert!
	•	宏展开阶段不做 layout 计算，只生成可 typeck 的表达式节点，并携带“特权标记”。
	•	在 HIR/THIR 上新增一个内部 attribute/flag（例如 ExprKind::Field { .., privileged: bool } 或一个 wrapper expr kind）。
	•	在 rustc_privacy 的检查流程中识别该标记并跳过字段可见性检查。
	•	priv_field_ptr! 生成 &raw const (*base).field / &raw mut (*base).field（概念等价），但字段解析绕过 privacy。

5.2 关键编译阶段与 hook 点
	1.	Macro expansion
	•	解析 token：
	•	priv_access!( <expr> . <ident> )
	•	priv_field_ptr!( <expr> , <type_path> , <ident> )
	•	输出 HIR 友好的 AST（确保能通过 parser）
	2.	Name resolution / Type checking
	•	priv_access!：走常规字段解析逻辑，但附带 privileged 标记
	•	priv_field_ptr!：
	•	强制 base_expr 与 TypePath 匹配（必要时插入隐式引用/解引用）
	•	生成 raw addr-of 表达式节点
	3.	Privacy checking
	•	修改检查逻辑：遇到 privileged field access => bypass
	•	仍保留其他合法性检查（例如未定义字段、类型不匹配等由 typeck 负责）
	4.	MIR building / codegen
	•	生成正常 field projection 或 addr-of projection
	•	不需要显式布局 offset 常量

5.3 语义细节：只读限制
	•	在 HIR/MIR 中判断该表达式是否处于赋值 LHS：
	•	priv_access!(x.f) 作为 place：默认报错（unless -Z priv-access-write=allow）
	•	priv_field_ptr! 永远返回 raw pointer；是否写由用户对 *mut 解引用决定

5.4 layout fingerprint（可选）
	•	实现 priv_layout_fingerprint!(TypePath)：在 const-eval 可用的位置产出 u64
	•	fingerprint 组成建议：
	•	size, align
	•	字段数量
	•	每字段 offset + size + align
	•	enum discriminant/variant layout 信息（如果 TypePath 可能是 enum）
	•	priv_layout_assert!(TypePath, expected) 展开为 const 上下文断言

5.5 错误提示设计

错误必须明确指出：
	•	“此宏是特权访问，需启用 #![feature(priv_access)]”
	•	“此宏必须在 unsafe 中使用”
	•	“仅支持 expr.field 形式”
	•	“默认禁止写访问；如需写，启用 -Z priv-access-write=allow”（并强调风险）

⸻

6. 实现方案 B：rustc wrapper 插件（不 patch 的近似实现）

结论先说：priv_field_ptr! 可以比较干净地做；priv_access!(cell.borrow) 做不到真正“字段访问语义放行”，只能伪装成“宏调用 + 插件改写为 offset/ptr 读取”。

6.1 架构
	•	提供一个 my-rustc wrapper：基于 rustc_driver + rustc_interface
	•	用户通过 RUSTC_WRAPPER=my-rustc cargo build 使用
	•	流程中注册 pass：
	•	在拿到 TyCtxt 后扫描 crate 中的“占位宏调用”（例如 priv_access! / priv_field_ptr! 的展开产物）
	•	计算 layout（layout_of）并将宏调用替换为等价的 raw pointer 读写表达式（或注入 const offset）

6.2 宏形态（占位）

因为 proc-macro 不能拿到布局信息，建议让 priv_access!/priv_field_ptr! 都是普通 macro_rules! 或空实现，然后由 driver pass 识别某种标记：
	•	例如展开成一个从未使用的 intrinsic 调用：__priv_access_placeholder!(...)
	•	pass 识别后在 HIR/MIR 中替换

6.3 替换策略
	•	priv_field_ptr!：替换为 ((base as *const u8).add(offset) as *const FieldTy)
	•	priv_access!(expr.field)：替换为 *priv_field_ptr!(...) 的读操作
	•	这需要推导 TypePath 与 FieldTy，可能要求用户更显式（否则推导困难）
	•	因为无法让真正字段访问节点通过 privacy check，必须避开字段访问语义

6.4 局限
	•	宏用起来可能需要显式 type：priv_access!(cell, std::cell::RefCell<T>, borrow)
	•	或要求用户提供 TypePath（否则插件推导成本很高且易错）
	•	相比 rustc patch 方案，“像字段访问一样”的手感会差一些

⸻

7. 兼容性与维护策略

7.1 Nightly 锁定
	•	两方案都建议 nightly（A 必须，B 基本也必须，因为要依赖 rustc_private）
	•	对外声明：本工具与特定 nightly 版本绑定（例如通过 rust-toolchain.toml 固定）

7.2 标准库实现变化
	•	RefCell 内部字段名/结构可能随版本变化；建议：
	•	将目标字段访问封装在单独 crate（例如 priv_std_introspect），集中管理字段名差异
	•	或提供“按字段索引访问”的 fallback（但可读性差，不推荐）

⸻

8. 测试计划

8.1 编译期测试（UI tests）
	•	未开启 feature gate：报错信息正确
	•	未在 unsafe 中使用：报错信息正确
	•	字段不存在：报错与普通字段访问一致或更清晰
	•	类型不匹配：priv_field_ptr! 报错提示 TypePath 不匹配 base_expr
	•	默认禁止写：priv_access!(x.f) = ... 报错

8.2 运行时测试
	•	对自定义结构体：
	•	私有字段读取正确
	•	priv_field_ptr! 指针读到与普通 impl 内部读一致
	•	对 RefCell：
	•	只读观测 borrow flag，在不同借用状态下数值变化符合预期（注意：实现细节可能变，测试应宽松：只验证“状态变化”而非具体数值编码）

8.3 代码生成测试（可选）
	•	确认 priv_field_ptr! 生成的是字段投影/GEP，而不是依赖硬编码 offset（A 方案）
	•	LTO/跨 crate 内联下行为一致

⸻

9. 交付物与目录结构建议（给 AI vibe code 用）

9.1 方案 A（rustc patch）交付物
	•	rustc fork 分支：
	•	新 feature gate priv_access
	•	新 builtin macros
	•	rustc_privacy 修改：识别 privileged field access
	•	测试：src/test/ui/priv-access/*
	•	示例 crate：
	•	examples/priv_access_refcell.rs

9.2 方案 B（wrapper 插件）交付物
	•	crates/priv_access_macros/（占位宏定义）
	•	crates/priv_access_driver/（rustc wrapper 可执行）
	•	crates/priv_access_runtime/（可选：统一封装 unsafe 读写工具）
	•	示例工程（workspace）：
	•	演示 RUSTC_WRAPPER=... cargo test

⸻

10. 关键实现决策（建议默认选项）

推荐默认做 方案 A，理由：
	•	priv_access!(cell.borrow) 的“像字段访问一样”体验只能靠 patch 做到真正语义放行
	•	priv_field_ptr! 在 patch 方案中也更干净：编译器直接生成字段投影取址，不需要暴露 offset

并且建议默认策略：
	•	仅允许读取（priv_access! rvalue-only）
	•	强制 unsafe
	•	debug/test 才允许（通过 -Z 或 cfg 控制）

⸻

11. 里程碑拆解（vibe code 友好）

Milestone 1：priv_field_ptr! 最小闭环（方案 A）
	•	增加 feature gate + builtin macro
	•	支持 &T / &mut T 返回 *const/*mut FieldTy
	•	绕过 privacy
	•	UI tests 覆盖基本报错

Milestone 2：priv_access! 只读
	•	实现 priv_access!(expr.field) => privileged field expr
	•	privacy bypass
	•	禁止赋值写
	•	tests

Milestone 3：可选 layout fingerprint/assert
	•	实现 fingerprint query 与 const 输出
	•	提供 assert 宏
	•	tests

Milestone 4：策略限制与硬化
	•	crate 白名单 / cfg 限制 / -Z 开关
	•	更好的错误信息与文档

⸻

12. 风险与缓解
	•	破坏 std 不变量：默认只读 + unsafe + 限制范围
	•	nightly API 演进：固定 rust-toolchain 版本；每次升级跑 UI tests
	•	字段名变动：集中封装访问点，避免业务代码散落字段名

