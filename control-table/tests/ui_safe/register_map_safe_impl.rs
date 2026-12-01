// Hole: `RegisterMap` is a safe trait whose `base` the byte methods dereference.
// Refused by: `RegisterMap` is an `unsafe trait` (E0200).
#![allow(unused)]
use control_table::{RegisterFile, RegisterMap, SectionMeta};

struct Nowhere;

impl RegisterMap for Nowhere {
    const SIZE: usize = 4;
    const WRITABLE: &'static [u32] = &[0xF];
    const SECTIONS: &'static [SectionMeta] = &[];
    fn base(&self) -> *mut u8 {
        core::ptr::dangling_mut()
    }
}

fn main() {
    Nowhere.write(0, &[1, 2, 3, 4]).unwrap();
}
