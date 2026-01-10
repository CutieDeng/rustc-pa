pub const fn field_hash(s: &str) -> u64 {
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

pub trait PrivFieldPtrBase<T> {
    type Ptr<F>;
}

impl<'a, T> PrivFieldPtrBase<T> for &'a T {
    type Ptr<F> = *const F;
}

impl<'a, T> PrivFieldPtrBase<T> for &'a mut T {
    type Ptr<F> = *mut F;
}

impl<T> PrivFieldPtrBase<T> for *const T {
    type Ptr<F> = *const F;
}

impl<T> PrivFieldPtrBase<T> for *mut T {
    type Ptr<F> = *mut F;
}

#[doc(hidden)]
#[inline(always)]
pub unsafe fn __priv_field_ptr_placeholder<T, F, B, const HASH: u64>(_: B) -> B::Ptr<F>
where
    B: PrivFieldPtrBase<T>,
{
    panic!("priv_field_ptr! requires the priv_access_driver wrapper");
}

#[doc(hidden)]
#[inline(always)]
pub unsafe fn __priv_access_placeholder<T, F, B, const HASH: u64>(_: B) -> F
where
    B: PrivFieldPtrBase<T>,
{
    panic!("priv_access! requires the priv_access_driver wrapper");
}

#[macro_export]
macro_rules! priv_field_ptr {
    ($base:expr, $ty:path, $field:ident) => {{
        $crate::__priv_field_ptr_placeholder::<
            $ty,
            _,
            _,
            { $crate::field_hash(::core::stringify!($field)) },
        >($base)
    }};
}

#[macro_export]
macro_rules! priv_access {
    ($base:expr, $ty:path, $field:ident) => {{
        $crate::__priv_access_placeholder::<
            $ty,
            _,
            _,
            { $crate::field_hash(::core::stringify!($field)) },
        >($base)
    }};
}
