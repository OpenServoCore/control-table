// Each host-writable bool or enum byte, array elements included, takes one of
// the table's 255 allowed rules; one more fails the build and says why.
use control_table::{Block, Section, Table};

#[repr(C)]
#[derive(Block)]
pub struct Flags {
    pub flags: [bool; 256],
}

pub mod s {
    use super::*;

    #[repr(C)]
    #[derive(Section)]
    #[ct_section(base = 0, size = 256)]
    pub struct S {
        pub f: Flags,
    }
}

#[repr(C)]
#[derive(Table)]
#[ct_table(size = 256)]
pub struct Regs {
    pub s: s::S,
}

fn main() {}
