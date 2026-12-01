// Refuses: a `bitflags` type as a field without `#[derive(Flags)]`; nothing
// vouches for its layout or gives its mask and names.
// Refused by: `TypeRules` is not implemented for it (E0277), with a note
// naming the derive.
#![allow(unused)]

bitflags::bitflags! {
    #[derive(Copy, Clone)]
    pub struct Fault: u16 {
        const STALL = 1;
    }
}

#[repr(C)]
#[derive(control_table::Block)]
pub struct B {
    pub fault: Fault,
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
