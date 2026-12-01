// Helpers for the code the Flags derive generates.

pub use bitflags::{Flag, Flags};

// The trait `bitflags!` implements to name its internal field type. The
// derive checks a type's field against it, so a look-alike trait in the
// user's crate cannot stand in for it.
pub use bitflags::__private::PublicFlags;

// The bits of a `width`-byte field.
const fn width_bits(width: usize) -> u32 {
    if width >= 4 {
        u32::MAX
    } else {
        (1u32 << (8 * width)) - 1
    }
}

// The right side of a flags field's `bits` rule: the bits the type defines,
// cut to the field's width. `None` when that is every bit, since the rule
// could never fail.
pub const fn mask_rule(all: u32, width: usize) -> Option<u32> {
    let full = width_bits(width);
    let m = all & full;
    if m == full { None } else { Some(m) }
}

// How many of `flags` have a name, the length of the descriptor's list.
pub const fn named_count<T>(flags: &[Flag<T>]) -> usize {
    let mut n = 0;
    let mut i = 0;
    while i < flags.len() {
        if flags[i].is_named() {
            n += 1;
        }
        i += 1;
    }
    n
}

// A named flag's bits for the descriptor, cut to the field's width.
pub const fn flag_mask(bits: u32, width: usize) -> u32 {
    bits & width_bits(width)
}
