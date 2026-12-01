// Refuses: a flags type wider than 4 bytes; the cell moves fields of 1, 2
// or 4 bytes whole and the mask rule compares 32 bits.
// Refused by: the derive's size assert (E0080).
#![allow(unused)]

bitflags::bitflags! {
    #[derive(Copy, Clone, control_table::Flags)]
    pub struct Wide: u64 {
        const HIGH = 1 << 40;
    }
}

fn main() {}
