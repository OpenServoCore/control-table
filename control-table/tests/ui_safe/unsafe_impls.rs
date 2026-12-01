// Guards: every trait the checks and the typed access trust stays an
// `unsafe trait`, so safe code cannot describe a layout or a type by hand.
// Refused by: E0200 on each impl.
#![allow(unused)]
use control_table::__private::{AllowedRule, BlockLayout, CmpRule, TypeRules};
use control_table::{FieldDesc, FieldKind, RegisterMap, Scalar, SectionOf};

struct Nowhere;

// `base` is dereferenced by the byte methods.
impl RegisterMap for Nowhere {
    const SIZE: usize = 4;
    const WRITABLE: &'static [u32] = &[0xF];
    fn base(&self) -> *mut u8 {
        core::ptr::dangling_mut()
    }
}

#[derive(Copy, Clone)]
#[repr(u8)]
enum Two {
    A = 0,
    B = 1,
}

// `get` loads any byte as a `Two`.
impl Scalar for Two {}

// A byte that is not a variant passes the write check.
impl TypeRules for Two {
    const INIT: Self = Two::A;
    const ALLOWED: Option<&'static [u8]> = Some(&[0, 1, 2]);
    const MASK: Option<u32> = None;
    const KIND: FieldKind = FieldKind::Uint;
}

// A token of this section works on a table that does not hold it.
impl SectionOf<Nowhere> for Two {}

// A block that lists no rule for its enum byte.
impl BlockLayout for Two {
    const WRITABLE: &'static [(u16, u16)] = &[(0, 1)];
    const CMP_RULES: &'static [CmpRule] = &[];
    const ALLOWED_RULES: &'static [AllowedRule] = &[];
    const FIELDS: &'static [FieldDesc] = &[];
    const UNITS: &'static [(u16, u16, u16)] = &[(0, 1, 1)];
}

fn main() {}
