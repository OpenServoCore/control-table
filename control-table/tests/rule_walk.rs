//! The write check finds the rules of a span through an index the Table
//! derive builds, one entry per 32 bytes of the map. This table has rules on
//! both sides of the 32 and 64 byte marks, and for every span the walk has to
//! visit the rules a scan of the whole list finds.

#![allow(unused)]
use control_table::__private::for_each_rule;
use control_table::{Block, Enum, RegisterMap, Table};

#[repr(u8)]
#[derive(Copy, Clone, Enum)]
pub enum Mode {
    Off = 0,
    On = 1,
}

#[repr(C)]
#[derive(Block)]
pub struct Low {
    #[ct_field(le = 9u8)]
    pub a: u8,
    pub m0: Mode,
    #[ct_field(skip)]
    pub _rsvd: [u8; 2],
    #[ct_field(le = 1000i32)]
    pub b: i32,
    pub plain: [u8; 20],
    // The last field before address 32, and the first one after it.
    #[ct_field(within = (1i32, 9i32))]
    pub c: i32,
    #[ct_field(ge = 1i32)]
    pub d: i32,
    pub flags: [bool; 3],
    pub m1: Mode,
}

#[repr(C)]
#[derive(Block)]
pub struct High {
    #[ct_field(lt = 100u16)]
    pub e: u16,
    pub modes: [Mode; 2],
    pub plain: [u8; 18],
    // The last field before address 64, and the first one after it.
    #[ct_field(le = 5u16)]
    pub g: u16,
    #[ct_field(ge = 1u16)]
    pub h: u16,
    pub on: bool,
    pub m: Mode,
}

mod low {
    use super::Low;
    use control_table::Section;

    #[repr(C)]
    #[derive(Section)]
    #[ct_section(base = 0, size = 40)]
    pub struct LowSection {
        pub low: Low,
    }
}

mod high {
    use super::High;
    use control_table::Section;

    #[repr(C)]
    #[derive(Section)]
    #[ct_section(base = 40, size = 40)]
    pub struct HighSection {
        pub high: High,
        #[ct_section(skip)]
        pub _tail: [u8; 12],
    }
}

#[repr(C)]
#[derive(Table)]
#[ct_table(size = 80)]
pub struct Regs {
    pub low: low::LowSection,
    pub high: high::HighSection,
}

#[test]
fn the_walk_visits_the_rules_a_full_scan_finds_for_every_span() {
    let allowed = RegsCell::ALLOWED_RULES;
    let cmp = RegsCell::CMP_RULES;
    assert_eq!((allowed.len(), cmp.len()), (9, 7));

    for lo in 0..RegsCell::SIZE {
        for hi in lo + 1..=RegsCell::SIZE {
            let mut got_allowed = Vec::new();
            let mut got_cmp = Vec::new();
            for_each_rule::<RegsCell>(
                lo,
                hi,
                |r| {
                    got_allowed.push(r.addr);
                    Ok(())
                },
                |r| {
                    got_cmp.push((r.addr, r.spec, r.val));
                    Ok(())
                },
            )
            .unwrap();

            let want_allowed: Vec<u16> = allowed
                .iter()
                .filter(|r| (lo..hi).contains(&(r.addr as usize)))
                .map(|r| r.addr)
                .collect();
            let want_cmp: Vec<(u16, u16, u32)> = cmp
                .iter()
                .filter(|r| (r.addr as usize) < hi && r.end() > lo)
                .map(|r| (r.addr, r.spec, r.val))
                .collect();
            assert_eq!(
                got_allowed, want_allowed,
                "enum and bool rules in [{lo}, {hi})"
            );
            assert_eq!(got_cmp, want_cmp, "compare rules in [{lo}, {hi})");
        }
    }
}
