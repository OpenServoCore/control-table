// Refuses: `as = Type` on a field that is not an integer.
// Refused by: the Block derive ("`as = Type` needs an integer field").
#![allow(unused)]

#[derive(Copy, Clone)]
pub struct On(bool);

#[repr(C)]
#[derive(control_table::Block)]
pub struct B {
    #[ct_field(as = On)]
    pub on: bool,
}

mod sec {
    use super::B;
    use control_table::Section;

    #[repr(C)]
    #[derive(Section)]
    #[ct_section(base = 0, size = 1)]
    pub struct Sec {
        pub b: B,
    }
}

#[repr(C)]
#[derive(control_table::Table)]
#[ct_table(size = 1)]
pub struct Regs {
    pub sec: sec::Sec,
}

fn main() {}
