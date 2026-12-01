// Hole: a compare rule loads its register side at the guarded field's width, so a
// register of another width is read in part, or past its end into the next field.
// Refused by: a const assert in the Table derive. Each side of a rule is one whole
// field of the rule's width.
#![allow(unused)]

#[repr(C)]
#[derive(control_table::Block)]
pub struct Caps {
    pub ceiling: u16,
    #[ct_field(le = &addr::limits::caps::CEILING)]
    pub level: u8,
    pub spare: u8,
}

pub mod limits {
    use super::Caps;

    #[repr(C)]
    #[derive(control_table::Section)]
    #[ct_section(base = 0, size = 4)]
    pub struct Limits {
        pub caps: Caps,
    }
}

#[repr(C)]
#[derive(control_table::Table)]
#[ct_table(size = 4)]
pub struct Narrow {
    pub limits: limits::Limits,
}

fn main() {}
