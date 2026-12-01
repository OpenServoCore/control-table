// Refuses: an order compare on a flags field; only the bit rules mean
// something on a set of flags.
// Refused by: the Block derive ("A `Flags` field takes only the `bits` and
// `max_ones` keys").
#![allow(unused)]

#[derive(Copy, Clone, control_table::Flags)]
pub struct Limit(u8);

bitflags::bitflags! {
    impl Limit: u8 {
        const CEILING = 1;
    }
}

#[repr(C)]
#[derive(control_table::Block)]
pub struct B {
    #[ct_field(le = 3u8)]
    pub limit: Limit,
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
