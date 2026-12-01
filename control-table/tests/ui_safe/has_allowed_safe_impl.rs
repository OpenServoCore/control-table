// Hole: `HasAllowed` is a safe trait the enum check trusts.
// Refused by: `HasAllowed` is an `unsafe trait` (E0200).
#![allow(unused)]
use control_table::HasAllowed;

#[repr(u8)]
#[derive(Copy, Clone)]
enum Two {
    A = 0,
    B = 1,
}

impl HasAllowed for Two {
    const ALLOWED: &'static [u8] = &[0, 1, 2];
    const VARIANTS: &'static [control_table::EnumVariant] = &[];
}

fn main() {}
