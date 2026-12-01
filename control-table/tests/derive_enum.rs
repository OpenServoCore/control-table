//! What the Enum derive says about an enum: its valid bytes, its variant
//! names and its starting value. The Block derive reads them through the
//! hidden `TypeRules` trait.

use control_table::__private::TypeRules;
use control_table::descriptor::{EnumVariant, FieldKind};
use control_table::{Block, Enum, Error, RegisterFile, Table, ValidationKind};

#[derive(Copy, Clone, PartialEq, Debug, Enum)]
#[repr(u8)]
enum Mode {
    OpenLoop = 0,
    Current = 1,
}

#[derive(Copy, Clone, PartialEq, Debug, Enum)]
#[repr(u8)]
enum Counted {
    A,
    B,
    C,
}

// Gaps between the values, and a `#[default]` that is not the first variant.
#[derive(Copy, Clone, PartialEq, Debug, Default, Enum)]
#[repr(u8)]
pub enum Gear {
    Low = 2,
    #[default]
    Mid = 5,
    High = 200,
}

#[test]
fn the_valid_bytes_are_the_discriminants_in_source_order() {
    assert_eq!(Mode::ALLOWED, Some(&[0u8, 1][..]));
    assert_eq!(Counted::ALLOWED, Some(&[0u8, 1, 2][..]));
    assert_eq!(Gear::ALLOWED, Some(&[2u8, 5, 200][..]));
}

fn variants(kind: FieldKind) -> &'static [EnumVariant] {
    match kind {
        FieldKind::Enum(v) => v,
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_kind_pairs_each_name_with_its_value() {
    let named = |name, value| EnumVariant { name, value };
    assert_eq!(
        variants(Mode::KIND),
        [named("OpenLoop", 0), named("Current", 1)]
    );
    assert_eq!(
        variants(Gear::KIND),
        [named("Low", 2), named("Mid", 5), named("High", 200)]
    );
}

#[test]
fn the_starting_value_is_the_default_variant_or_the_first() {
    assert_eq!(Mode::INIT, Mode::OpenLoop);
    assert_eq!(Counted::INIT, Counted::A);
    assert_eq!(Gear::INIT, Gear::Mid);
}

#[repr(C)]
#[derive(Block)]
pub struct Drive {
    pub gear: Gear,
    pub spare: u8,
}

mod control {
    use super::Drive;
    use control_table::Section;

    #[repr(C)]
    #[derive(Section)]
    #[ct_section(base = 0, size = 2)]
    pub struct Control {
        pub drive: Drive,
    }
}

#[repr(C)]
#[derive(Table)]
#[ct_table(size = 2)]
pub struct Regs {
    pub control: control::Control,
}

#[test]
fn a_field_starts_at_the_default_and_takes_only_a_variant() {
    use addr::control::drive::GEAR;
    let regs = RegsCell::new();
    assert_eq!(regs.get(field::control::drive::GEAR), Gear::Mid);
    assert_eq!(Regs::new().control.drive.gear, Gear::Mid);

    regs.write(GEAR, &[200]).unwrap();
    assert_eq!(regs.get(field::control::drive::GEAR), Gear::High);
    for bad in [0u8, 3, 201] {
        assert_eq!(
            regs.write(GEAR, &[bad]),
            Err(Error::ValidationError(ValidationKind::Enum))
        );
    }
}
