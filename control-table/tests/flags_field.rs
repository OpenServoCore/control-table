//! A flags type as a table field, through `#[derive(Flags)]` (feature
//! `bitflags`): the mask rule on host writes, typed `get` / `set`, the
//! descriptor's flag names, and a read-only field with names and no rule.

use control_table::{
    Block, Enum, Error, FieldKind, FlagDesc, Flags, RegisterFile, RegisterMap, StagedWrites, Table,
    ValidationKind,
};

#[derive(Copy, Clone, PartialEq, Eq, Debug, Flags)]
pub struct Fault(u16);

bitflags::bitflags! {
    impl Fault: u16 {
        const OVER_CURRENT = 1 << 0;
        const OVER_TEMP = 1 << 1;
        const STALL = 1 << 2;
        // An alias and a composite: both named, both listed.
        const HOT = Self::OVER_TEMP.bits();
        const MOTOR = Self::OVER_CURRENT.bits() | Self::STALL.bits();
        // Known but unnamed: accepted, not listed.
        const _ = 1 << 8;
    }
}

#[derive(Copy, Clone, PartialEq, Eq, Debug, Flags)]
pub struct Caps(u32);

bitflags::bitflags! {
    impl Caps: u32 {
        const TEL_ROWS = 1 << 0;
        const EXPERIMENT = 1 << 1;
    }
}

#[derive(Copy, Clone, PartialEq, Eq, Debug, Flags)]
pub struct Limit(u8);

bitflags::bitflags! {
    impl Limit: u8 {
        const CEILING = 1 << 0;
        const YIELD = 1 << 1;
        const ENDSTOP = 1 << 2;
    }
}

// Every bit known (bitflags' idiom for bits defined elsewhere): no rule.
#[derive(Copy, Clone, PartialEq, Eq, Debug, Flags)]
pub struct Raw(u8);

bitflags::bitflags! {
    impl Raw: u8 {
        const LOW = 1 << 0;
        const _ = !0;
    }
}

// `#[repr(transparent)]` is allowed and changes nothing.
#[derive(Copy, Clone, PartialEq, Eq, Debug, Flags)]
#[repr(transparent)]
pub struct Ext(u8);

bitflags::bitflags! {
    impl Ext: u8 {
        const A = 1 << 0;
        const B = 1 << 1;
    }
}

#[repr(u8)]
#[derive(Copy, Clone, PartialEq, Debug, Enum)]
pub enum Mode {
    Idle = 0,
    Run = 1,
}

pub trait Hooks {
    fn on_mask(&mut self, v: Fault);
}

#[repr(C)]
#[derive(Block)]
#[ct_block(hooks = Hooks)]
pub struct Status {
    // offset 0
    #[ct_field(access = ro)]
    pub fault: Fault,
    // offset 2
    #[ct_field(hook = on_mask)]
    pub fault_mask: Fault,
    // offset 4
    #[ct_field(access = ro)]
    pub caps: Caps,
    // offset 8
    pub limit: Limit,
    // offset 9: exactly one limit bit or none
    #[ct_field(max_ones = 1)]
    pub one_limit: Limit,
    // offset 10: the field's own `bits` replaces the type's mask
    #[ct_field(bits = 0x03u8)]
    pub narrow: Limit,
    // offset 11
    pub raw: Raw,
    // offset 12
    pub ext: Ext,
    // offset 13
    pub mode: Mode,
    // offset 14
    pub per_axis: [Limit; 2],
}

mod status {
    use super::Status;
    use control_table::Section;

    #[repr(C)]
    #[derive(Section)]
    #[ct_section(base = 0, size = 16)]
    pub struct StatusSec {
        pub status: Status,
    }
}

#[repr(C)]
#[derive(Table)]
#[ct_table(size = 16)]
pub struct Regs {
    pub status: status::StatusSec,
}

use addr::status::status as a;
use field::status::status as f;

const COMPARE: Result<(), Error> = Err(Error::Validation(ValidationKind::Compare));

#[test]
fn flags_field_starts_empty() {
    let regs = RegsCell::new();
    assert_eq!(regs.get(f::FAULT), Fault::empty());
    assert_eq!(regs.get(f::CAPS), Caps::empty());
    assert_eq!(Regs::new().status.status.limit, Limit::empty());
}

#[test]
fn flags_field_refuses_unknown_bits_from_the_host() {
    let regs = RegsCell::new();
    assert_eq!(regs.write(a::FAULT_MASK, &0x0008u16.to_le_bytes()), COMPARE);
    assert_eq!(regs.write(a::FAULT_MASK, &0x8000u16.to_le_bytes()), COMPARE);
    assert_eq!(regs.write(a::LIMIT, &[0x08]), COMPARE);
    assert_eq!(regs.get(f::FAULT_MASK), Fault::empty());
    // A staged write runs the same rule.
    let mut staged = StagedWrites::<RegsCell>::new();
    assert_eq!(regs.stage(a::LIMIT, &[0x80], &mut staged), COMPARE);
}

#[test]
fn flags_field_takes_known_bits_composites_and_unnamed_known_bits() {
    let regs = RegsCell::new();
    regs.write(a::FAULT_MASK, &0x0107u16.to_le_bytes()).unwrap();
    assert_eq!(regs.get(f::FAULT_MASK).bits(), 0x0107);
    assert!(regs.get(f::FAULT_MASK).contains(Fault::MOTOR | Fault::HOT));
    regs.write(a::LIMIT, &[0x07]).unwrap();
    assert_eq!(regs.get(f::LIMIT), Limit::all());
}

#[test]
fn flags_field_holds_unknown_bits_set_by_firmware() {
    // bitflags keeps unknown bits as a value; a typed set stores them and
    // every later access sees them, with no undefined behavior.
    let regs = RegsCell::new();
    regs.set(f::FAULT, Fault::from_bits_retain(0x8001));
    assert_eq!(regs.get(f::FAULT).bits(), 0x8001);
    let mut bytes = [0u8; 2];
    regs.read(a::FAULT, &mut bytes).unwrap();
    assert_eq!(bytes, [0x01, 0x80]);
    assert_eq!(regs.into_inner().status.status.fault.bits(), 0x8001);
}

#[test]
fn flags_field_moves_as_its_integer() {
    let regs = RegsCell::new();
    regs.set(f::CAPS, Caps::TEL_ROWS | Caps::EXPERIMENT);
    let mut bytes = [0u8; 4];
    regs.read(a::CAPS, &mut bytes).unwrap();
    assert_eq!(u32::from_le_bytes(bytes), 3);
    regs.write(a::FAULT_MASK, &[0x02]).unwrap(); // half the field
    assert_eq!(regs.get(f::FAULT_MASK), Fault::OVER_TEMP);
}

#[test]
fn read_only_flags_field_has_no_rule_and_keeps_its_names() {
    let regs = RegsCell::new();
    assert_eq!(regs.write(a::FAULT, &[1, 0]), Err(Error::Access));
    assert_eq!(regs.write(a::CAPS, &[1, 0, 0, 0]), Err(Error::Access));
    regs.set(f::FAULT, Fault::STALL);
    assert_eq!(regs.get(f::FAULT), Fault::STALL);
    let fault = Regs::FIELDS.iter().find(|d| d.name == "fault").unwrap();
    assert!(!fault.writable);
    assert!(matches!(fault.kind, FieldKind::Flags(_)));
    // Rules: fault_mask, limit, one_limit (max_ones), narrow (bits),
    // ext, per_axis x2. None for the read-only fields or `raw`.
    let addrs: Vec<u16> = <RegsCell as RegisterMap>::CMP_RULES
        .iter()
        .map(|r| r.addr)
        .collect();
    assert_eq!(addrs, [2, 8, 9, 9, 10, 12, 14, 15]);
}

fn flag_names(name: &str) -> &'static [FlagDesc] {
    let d = Regs::FIELDS.iter().find(|d| d.name == name).unwrap();
    match d.kind {
        FieldKind::Flags(names) => names,
        other => panic!("{name}: {other:?}"),
    }
}

#[test]
fn flags_descriptor_lists_named_flags_in_order() {
    let named = |name, mask| FlagDesc { name, mask };
    assert_eq!(
        flag_names("fault_mask"),
        [
            named("OVER_CURRENT", 0x0001),
            named("OVER_TEMP", 0x0002),
            named("STALL", 0x0004),
            named("HOT", 0x0002),
            named("MOTOR", 0x0005),
        ]
    );
    let fault = Regs::FIELDS
        .iter()
        .find(|d| d.name == "fault_mask")
        .unwrap();
    assert_eq!((fault.width, fault.min, fault.max), (2, None, None));
    assert_eq!(
        flag_names("caps"),
        [named("TEL_ROWS", 1), named("EXPERIMENT", 2)]
    );
    assert_eq!(flag_names("raw"), [named("LOW", 1)]);
}

#[test]
fn a_flags_array_has_the_names_and_a_count() {
    let per_axis = Regs::FIELDS.iter().find(|d| d.name == "per_axis").unwrap();
    assert_eq!((per_axis.width, per_axis.count), (2, 2));
    assert_eq!(flag_names("per_axis").len(), 3);
    let mode = Regs::FIELDS.iter().find(|d| d.name == "mode").unwrap();
    assert!(matches!(mode.kind, FieldKind::Enum(v) if v.len() == 2));
}

#[test]
fn flags_field_max_ones_adds_a_rule() {
    let regs = RegsCell::new();
    regs.write(a::ONE_LIMIT, &[0x04]).unwrap();
    assert_eq!(regs.write(a::ONE_LIMIT, &[0x03]), COMPARE);
    assert_eq!(regs.write(a::ONE_LIMIT, &[0x08]), COMPARE);
}

#[test]
fn flags_field_bits_replaces_the_type_mask() {
    let regs = RegsCell::new();
    regs.write(a::NARROW, &[0x03]).unwrap();
    assert_eq!(regs.write(a::NARROW, &[0x04]), COMPARE);
}

#[test]
fn all_bits_known_flags_get_no_rule() {
    let regs = RegsCell::new();
    regs.write(a::RAW, &[0xFF]).unwrap();
    assert_eq!(regs.get(f::RAW).bits(), 0xFF);
}

#[test]
fn a_transparent_flags_type_is_a_field() {
    let regs = RegsCell::new();
    regs.write(a::EXT, &[0x03]).unwrap();
    assert_eq!(regs.get(f::EXT), Ext::A | Ext::B);
    assert_eq!(regs.write(a::EXT, &[0x04]), COMPARE);
}

#[test]
fn flags_array_checks_each_element() {
    let regs = RegsCell::new();
    regs.write(a::PER_AXIS, &[0x01, 0x04]).unwrap();
    assert_eq!(regs.get(f::PER_AXIS.at(1).unwrap()), Limit::ENDSTOP);
    assert_eq!(regs.write(a::PER_AXIS, &[0x01, 0x10]), COMPARE);
    assert_eq!(regs.write(a::PER_AXIS + 1, &[0x10]), COMPARE);
    regs.set(f::PER_AXIS.at(0).unwrap(), Limit::YIELD);
    let mut bytes = [0u8; 2];
    regs.read(a::PER_AXIS, &mut bytes).unwrap();
    assert_eq!(bytes, [0x02, 0x04]);
}

#[test]
fn plain_table_field_is_the_flags_type() {
    let mut regs = Regs::new();
    regs.status.status.fault_mask = Fault::OVER_CURRENT | Fault::STALL;
    assert_eq!(regs.as_bytes()[2..4], [0x05, 0x00]);
    regs.share().write(a::LIMIT, &[0x02]).unwrap();
    assert_eq!(regs.status.status.limit, Limit::YIELD);
}

#[test]
fn hook_gets_the_flags_value() {
    struct Seen(Option<Fault>);
    impl Hooks for Seen {
        fn on_mask(&mut self, v: Fault) {
            self.0 = Some(v);
        }
    }
    let regs = RegsCell::new();
    regs.write(a::FAULT_MASK, &[0x04, 0x00]).unwrap();
    let mut seen = Seen(None);
    regs.run_hooks(a::FAULT_MASK, 2, &mut seen);
    assert_eq!(seen.0, Some(Fault::STALL));
}
