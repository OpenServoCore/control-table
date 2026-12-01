//! Two holes the shared cell's first design left open, as safe code.
//!
//! A: an array of `bool` or enum elements took any byte from a host write.
//! B: a rule check read live table bytes with plain loads while another
//! context could store them, and a rule's register side could be a field of
//! another width than the field it guards.

#![allow(unused)]

use control_table::{
    Block, Enum, Error, RegisterFile, RegisterMap, StagedWrites, Table, ValidationKind,
};

#[repr(u8)]
#[derive(Copy, Clone, PartialEq, Debug, Enum)]
pub enum Mode {
    Idle = 0,
    Run = 1,
}

#[repr(C)]
#[derive(Block)]
pub struct G {
    pub modes: [Mode; 2],
    pub flags: [bool; 2],
    pub max: u16,
    #[ct_field(lt = &addr::s::g::MAX)]
    pub target: u16,
}

pub mod s {
    use super::G;

    #[repr(C)]
    #[derive(control_table::Section)]
    #[ct_section(base = 0, size = 8)]
    pub struct S {
        pub g: G,
    }
}

#[repr(C)]
#[derive(Table)]
#[ct_table(size = 8)]
pub struct Regs {
    pub s: s::S,
}

use addr::s::g as a;
use field::s::g as f;

const BAD: Result<(), Error> = Err(Error::ValidationError(ValidationKind::Enum));

#[test]
fn an_array_of_enum_or_bool_checks_every_element() {
    let cell = RegsCell::new();
    assert_eq!(cell.write(a::MODES, &[7, 9]), BAD);
    // The second element alone is bad: nothing is stored.
    assert_eq!(cell.write(a::MODES, &[1, 9]), BAD);
    assert_eq!(cell.write(a::MODES + 1, &[9]), BAD);
    assert_eq!(cell.write(a::FLAGS, &[1, 2]), BAD);
    // One span over both arrays, the bad byte last.
    assert_eq!(cell.write(a::MODES, &[1, 0, 1, 2]), BAD);
    let mut bytes = [0xFFu8; 4];
    cell.read(a::MODES, &mut bytes).unwrap();
    assert_eq!(bytes, [0; 4]);

    cell.write(a::MODES, &[1, 0, 0, 1]).unwrap();
    assert_eq!(cell.get(f::MODES.at(0).unwrap()), Mode::Run);
    assert_eq!(cell.get(f::MODES.at(1).unwrap()), Mode::Idle);
    assert!(cell.get(f::FLAGS.at(1).unwrap()));
}

#[test]
fn each_element_is_one_allowed_rule() {
    let rules = <RegsCell as RegisterMap>::ALLOWED_RULES;
    assert!(rules.iter().map(|r| r.addr).eq(0..4u16));
}

#[test]
fn the_plain_table_refuses_the_same_bytes() {
    let mut t = Regs::new();
    assert_eq!(t.share().write(a::MODES, &[7, 9]), BAD);
    assert_eq!(t.s.g.modes, [Mode::Idle; 2]);
}

#[test]
fn a_staged_array_write_is_checked_when_staged() {
    let cell = RegsCell::new();
    let mut staged = StagedWrites::<RegsCell>::new();
    assert_eq!(cell.stage(a::FLAGS, &[0, 3], &mut staged), BAD);
    assert!(staged.is_empty());
}

#[test]
fn a_write_inside_a_ruled_field_checks_the_merged_value() {
    let cell = RegsCell::new();
    cell.set(f::MAX, 0x0200);
    cell.set(f::TARGET, 0x01FF);
    // The high byte alone: the rule sees it over the live low byte.
    assert_eq!(
        cell.write(a::TARGET + 1, &[0x02]),
        Err(Error::ValidationError(ValidationKind::Compare))
    );
    assert_eq!(cell.write(a::TARGET + 1, &[0x00]), Ok(()));
    assert_eq!(cell.get(f::TARGET), 0x00FF);
}

/// The rule on `target` reads `max` while another thread stores it, all safe
/// code. Natively this run passes either way. Miri reports the plain rule
/// read as a data race, so it is the check that the read is a unit load.
#[test]
fn a_rule_read_races_a_typed_store_without_a_data_race() {
    let cell = RegsCell::new();
    let rounds = if cfg!(miri) { 200 } else { 20_000 };
    std::thread::scope(|s| {
        s.spawn(|| {
            for i in 0..rounds {
                cell.set(f::MAX, (i % 1000) as u16 + 10);
                cell.set(f::TARGET, (i % 7) as u16);
            }
        });
        s.spawn(|| {
            for i in 0..rounds {
                let _ = cell.write(a::TARGET, &[5, 0]);
                let _ = cell.write(a::TARGET + (i % 2) as u16, &[1]);
            }
        });
    });
    assert!(cell.get(f::MAX) >= 10);
}
