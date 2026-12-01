// A section field whose type has no `#[derive(Block)]`.
use control_table::Section;

#[repr(C)]
pub struct Plain {
    pub a: u16,
}

#[repr(C)]
#[derive(Section)]
#[ct_section(base = 0, size = 2)]
pub struct Sec {
    pub plain: Plain,
}

fn main() {}
