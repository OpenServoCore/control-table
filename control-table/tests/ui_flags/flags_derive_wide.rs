// Refuses: a flags type wider than 4 bytes; the cell moves fields of 1, 2
// or 4 bytes whole and the mask rule compares 32 bits.
// Refused by: the derive, which takes a `u8`, `u16`, `u32`, `i8`, `i16` or
// `i32`.
#![allow(unused)]

#[derive(Copy, Clone, control_table::Flags)]
pub struct Wide(u64);

bitflags::bitflags! {
    impl Wide: u64 {
        const HIGH = 1 << 40;
    }
}

fn main() {}
