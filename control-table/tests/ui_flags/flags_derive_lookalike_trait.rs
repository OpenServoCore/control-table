// Hole: a trait named `PublicFlags` in the user's crate gives the struct a
// `bool` field, and a hand-written `bitflags::Flags` impl makes it look like a
// flags type. A host byte of 2 would then be an invalid `bool`.
// Refused by: the derive checks the field against the internal type that
// `bitflags!` writes (E0277: the type has no such internal type).
#![allow(unused)]

pub trait PublicFlags {
    type Internal;
}

impl PublicFlags for Fake {
    type Internal = bool;
}

#[derive(Copy, Clone, control_table::Flags)]
pub struct Fake(<Fake as PublicFlags>::Internal);

impl Fake {
    pub const fn empty() -> Self {
        Fake(false)
    }

    pub const fn all() -> Self {
        Fake(true)
    }

    pub const fn bits(&self) -> u8 {
        self.0 as u8
    }
}

impl bitflags::Flags for Fake {
    const FLAGS: &'static [bitflags::Flag<Self>] = &[];
    type Bits = u8;

    fn bits(&self) -> u8 {
        Fake::bits(self)
    }

    fn from_bits_retain(bits: u8) -> Self {
        Fake(bits != 0)
    }
}

fn main() {}
