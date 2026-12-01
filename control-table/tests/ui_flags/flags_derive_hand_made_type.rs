// Refuses: `#[derive(Flags)]` on a hand-made `bitflags::Flags` type whose
// field is not an integer. `Flags` is a safe trait, so such a type may hold
// bytes that are not a valid value (here a `bool`), and the host writes any
// bit pattern the mask lets through.
// Refused by: the derive, which takes only an integer field or the field
// `bitflags!` writes (error at the field type).
#![allow(unused)]

#[derive(Copy, Clone)]
#[repr(C, align(2))]
pub struct Inner(bool, u8);

#[derive(Copy, Clone, control_table::Flags)]
pub struct Odd(Inner);

impl bitflags::Flags for Odd {
    const FLAGS: &'static [bitflags::Flag<Self>] = &[];
    type Bits = u16;
    fn bits(&self) -> u16 {
        0
    }
    fn from_bits_retain(_: u16) -> Self {
        Odd(Inner(false, 0))
    }
}

fn main() {}
