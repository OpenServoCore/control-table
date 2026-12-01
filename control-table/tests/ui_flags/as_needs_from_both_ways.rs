// Refuses: `as = Type` where `Type` does not convert both ways with the
// field's integer.
// Refused by: the `From` bounds the derive checks at the field (E0277).
#![allow(unused)]

#[derive(Copy, Clone)]
pub struct Gains(u16);

impl From<u16> for Gains {
    fn from(v: u16) -> Self {
        Gains(v)
    }
}

#[repr(C)]
#[derive(control_table::Block)]
pub struct B {
    #[ct_field(as = Gains)]
    pub gains: u16,
}

mod sec {
    use super::B;
    use control_table::Section;

    #[repr(C)]
    #[derive(Section)]
    #[ct_section(base = 0, size = 2)]
    pub struct Sec {
        pub b: B,
    }
}

#[repr(C)]
#[derive(control_table::Table)]
#[ct_table(size = 2)]
pub struct Regs {
    pub sec: sec::Sec,
}

fn main() {}
