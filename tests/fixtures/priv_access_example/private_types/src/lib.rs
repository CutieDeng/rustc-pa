pub struct PrivateBox {
    value: i32,
}

impl PrivateBox {
    pub fn new(value: i32) -> Self {
        Self { value }
    }

    pub fn value(&self) -> i32 {
        self.value
    }
}

pub struct Pair {
    pub left: i32,
    right: i32,
}

impl Pair {
    pub fn new(left: i32, right: i32) -> Self {
        Self { left, right }
    }

    pub fn right(&self) -> i32 {
        self.right
    }
}
