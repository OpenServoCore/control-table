// Refuses: `#[derive(Flags)]` on the struct that `bitflags!` declares itself.
// Its field has a type the macro keeps private, so the derive cannot check
// that every bit pattern is a valid value.
// Refused by: the derive, which says how to declare the struct.
#![allow(unused)]

bitflags::bitflags! {
    #[derive(Copy, Clone, control_table::Flags)]
    pub struct Fault: u8 {
        const STALL = 1;
    }
}

fn main() {}
