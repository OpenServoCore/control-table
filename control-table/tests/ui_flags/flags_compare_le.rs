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

fn main() {}
