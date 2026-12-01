//! `Field::width`: the bytes of the field a token names, the same as its
//! descriptor's `width`, and a constant.

use control_table::{Block, Enum, Table};

#[derive(Copy, Clone, PartialEq, Debug, Enum)]
#[repr(u8)]
pub enum Mode {
    Off = 0,
    On = 1,
}

#[derive(Copy, Clone, PartialEq, Debug)]
pub struct Scaled(u16);

impl From<u16> for Scaled {
    fn from(v: u16) -> Self {
        Scaled(v)
    }
}

impl From<Scaled> for u16 {
    fn from(v: Scaled) -> u16 {
        v.0
    }
}

#[repr(C)]
#[derive(Block)]
pub struct Mixed {
    pub wide: u64,
    pub word: u32,
    #[ct_field(as = Scaled)]
    pub scaled: u16,
    pub half: i16,
    pub points: [i16; 3],
    pub mode: Mode,
    pub on: bool,
}

mod mixed {
    use super::Mixed;
    use control_table::Section;

    #[repr(C)]
    #[derive(Section)]
    #[ct_section(base = 0, size = 24)]
    pub struct MixedSec {
        pub mixed: Mixed,
    }
}

#[repr(C)]
#[derive(Table)]
#[ct_table(size = 24)]
pub struct Regs {
    pub mixed: mixed::MixedSec,
}

use field::mixed::mixed as f;

/// The width is a constant, so it can size a buffer.
const POINTS_WIDTH: u16 = f::POINTS.width();
const _: [u8; 6] = [0; POINTS_WIDTH as usize];

fn desc_width(name: &str) -> u16 {
    Regs::FIELDS.iter().find(|d| d.name == name).unwrap().width
}

#[test]
fn a_token_has_the_width_of_its_descriptor() {
    let widths = [
        ("wide", f::WIDE.width()),
        ("word", f::WORD.width()),
        ("scaled", f::SCALED.width()),
        ("half", f::HALF.width()),
        ("points", f::POINTS.width()),
        ("mode", f::MODE.width()),
        ("on", f::ON.width()),
    ];
    for (name, width) in widths {
        assert_eq!(width, desc_width(name), "{name}");
    }
    assert_eq!(
        widths.map(|(_, w)| w),
        [8, 4, 2, 2, 6, 1, 1],
        "the widths of the types"
    );
}

#[test]
fn an_element_token_has_the_width_of_one_element() {
    for point in f::POINTS.elems() {
        assert_eq!(point.width(), 2);
    }
}

#[test]
fn a_field_ends_at_its_address_plus_its_width() {
    assert_eq!(f::WIDE.addr() + f::WIDE.width(), f::WORD.addr());
    assert_eq!(f::POINTS.addr() + f::POINTS.width(), f::MODE.addr());
    assert_eq!(f::ON.addr() + f::ON.width(), 24);
}
