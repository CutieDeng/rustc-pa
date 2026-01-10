#[cfg(test)]
mod tests {
    use priv_access::{priv_access, priv_field_ptr};
    use private_types::{Pair, PrivateBox};

    #[test]
    fn read_private_field_value() {
        let value = 123;
        let boxed = PrivateBox::new(value);
        let read: i32 = unsafe { priv_access!(&boxed, private_types::PrivateBox, value) };
        assert_eq!(read, value);
    }

    #[test]
    fn read_private_field_via_ptr() {
        let pair = Pair::new(10, 20);
        let ptr: *const i32 = unsafe { priv_field_ptr!(&pair, private_types::Pair, right) };
        let read = unsafe { *ptr };
        assert_eq!(read, 20);
    }

    #[test]
    fn write_private_field_via_ptr() {
        let mut pair = Pair::new(1, 2);
        let ptr: *mut i32 = unsafe { priv_field_ptr!(&mut pair, private_types::Pair, right) };
        unsafe { *ptr = 7 };
        assert_eq!(pair.right(), 7);
    }
}
