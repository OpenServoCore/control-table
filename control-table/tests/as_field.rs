//! `#[ct_field(as = Type)]` on an integer field: the field stays the integer
//! in the table, and `get` / `set` take and return `Type` through `From`
//! both ways. No glue for a type a bit-field crate makes.

use bitfield_struct::bitfield;
use control_table::{Block, Error, FieldKind, RegisterFile, Table, ValidationKind};

#[bitfield(u16)]
#[derive(PartialEq, Eq)]
pub struct Gains {
    #[bits(4)]
    pub p: u8,
    #[bits(4)]
    pub i: u8,
    pub d: u8,
}

// The shape modular-bitfield gives with `#[repr(u16)]`: bytes, align 1,
// `From` both ways.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub struct Packed {
    bytes: [u8; 2],
}

impl From<u16> for Packed {
    fn from(v: u16) -> Self {
        Packed {
            bytes: v.to_le_bytes(),
        }
    }
}

impl From<Packed> for u16 {
    fn from(v: Packed) -> u16 {
        u16::from_le_bytes(v.bytes)
    }
}

#[repr(C)]
#[derive(Block)]
pub struct Tuning {
    #[ct_field(as = Gains, bits = 0x0FFFu16)]
    pub gains: u16,
    #[ct_field(as = Packed, access = ro)]
    pub packed: u16,
    #[ct_field(as = Gains)]
    pub per_axis: [u16; 2],
}

mod tuning {
    use super::Tuning;
    use control_table::Section;

    #[repr(C)]
    #[derive(Section)]
    #[ct_section(base = 0, size = 8)]
    pub struct TuningSec {
        pub tuning: Tuning,
    }
}

#[repr(C)]
#[derive(Table)]
#[ct_table(size = 8)]
pub struct Regs {
    pub tuning: tuning::TuningSec,
}

use addr::tuning::tuning as a;
use field::tuning::tuning as f;

#[test]
fn as_field_get_and_set_take_the_type() {
    let regs = RegsCell::new();
    regs.set(f::GAINS, Gains::new().with_p(3).with_i(5).with_d(0x0A));
    let g: Gains = regs.get(f::GAINS);
    assert_eq!((g.p(), g.i(), g.d()), (3, 5, 0x0A));
    let mut bytes = [0u8; 2];
    regs.read(a::GAINS, &mut bytes).unwrap();
    assert_eq!(u16::from_le_bytes(bytes), 0x0A53);
}

#[test]
fn as_field_rules_run_on_the_integer() {
    let regs = RegsCell::new();
    regs.write(a::GAINS, &0x0FFFu16.to_le_bytes()).unwrap();
    assert_eq!(
        regs.write(a::GAINS, &0x1000u16.to_le_bytes()),
        Err(Error::Validation(ValidationKind::Compare))
    );
    assert_eq!(regs.write(a::PACKED, &[0, 0]), Err(Error::Access));
}

#[test]
fn as_field_keeps_the_integer_in_the_plain_table_and_descriptor() {
    let mut regs = Regs::new();
    regs.tuning.tuning.gains = 0x0123;
    assert_eq!(regs.share().get(f::GAINS).p(), 3);
    let d = Regs::FIELDS.iter().find(|d| d.name == "gains").unwrap();
    assert_eq!((d.kind, d.width), (FieldKind::Uint, 2));
}

#[test]
fn as_field_of_any_layout_moves_as_its_integer() {
    let regs = RegsCell::new();
    regs.set(
        f::PACKED,
        Packed {
            bytes: [0x34, 0x12],
        },
    );
    assert_eq!(regs.get(f::PACKED), Packed::from(0x1234));
}

#[test]
fn as_array_gives_typed_elements() {
    let regs = RegsCell::new();
    regs.set(f::PER_AXIS.at(1).unwrap(), Gains::from_bits(0xBEEF));
    assert_eq!(regs.get(f::PER_AXIS.at(1).unwrap()).into_bits(), 0xBEEF);
    let mut bytes = [0u8; 2];
    regs.read(a::PER_AXIS + 2, &mut bytes).unwrap();
    assert_eq!(bytes, [0xEF, 0xBE]);
}

#[test]
fn as_array_runs_convert_each_element() {
    let regs = RegsCell::new();
    let src = [Gains::from_bits(0x0123), Gains::from_bits(0x0456)];
    assert_eq!(regs.set_elems(f::PER_AXIS, 0, &src), 2);
    let mut bytes = [0u8; 4];
    regs.read(a::PER_AXIS, &mut bytes).unwrap();
    assert_eq!(bytes, [0x23, 0x01, 0x56, 0x04]);

    let mut back = [Gains::new(); 3];
    assert_eq!(regs.get_elems(f::PER_AXIS, 1, &mut back), 1);
    assert_eq!(back.map(|g| g.into_bits()), [0x0456, 0, 0]);
    assert_eq!(regs.set_elems(f::PER_AXIS, 2, &src), 0);
}
