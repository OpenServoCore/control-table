// A skipped section field whose type could have padding.
use control_table::{Block, Section};

#[repr(C)]
#[derive(Block)]
pub struct Blk {
    pub a: u32,
}

#[repr(C)]
#[derive(Copy, Clone)]
pub struct Padded {
    a: u8,
    b: u16,
}

impl Padded {
    pub const fn new() -> Self {
        Padded { a: 0, b: 0 }
    }
}

#[repr(C)]
#[derive(Section)]
#[ct_section(base = 0, size = 8)]
pub struct Sec {
    pub blk: Blk,
    #[ct_section(skip)]
    pub pad: Padded,
}

fn main() {}
