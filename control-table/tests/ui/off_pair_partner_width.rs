// An `off_pair` field whose partner, the other half of the aligned pair, is
// not one field of the same width.
use control_table::{Block, Table};

#[repr(C)]
#[derive(Block)]
pub struct Span {
    #[ct_field(ge = 100i16, off_pair)]
    pub lo: i16,
    pub a: u8,
    pub b: u8,
}

mod limits {
    use super::Span;
    use control_table::Section;

    #[repr(C)]
    #[derive(Section)]
    #[ct_section(base = 0, size = 4)]
    pub struct Limits {
        pub span: Span,
    }
}

#[repr(C)]
#[derive(Table)]
#[ct_table(size = 4)]
pub struct Regs {
    pub limits: limits::Limits,
}

fn main() {}
