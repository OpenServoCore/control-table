// A block without `#[repr(C)]` has no fixed field order.
use control_table::Block;

#[derive(Block)]
pub struct Limits {
    pub a: u8,
    pub b: u8,
}

fn main() {}
