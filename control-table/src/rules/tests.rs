use super::*;

use crate::units::A4;
use std::vec::Vec;

fn view_over<const N: usize>(storage: &mut A4<N>) -> View<'_> {
    // SAFETY: `storage` outlives the view and nothing else touches it.
    unsafe { View::new(storage.0.as_mut_ptr(), N, 0, &[]) }
}

// The tests name only aligned units of each rule's width over `A4`.
fn check(v: &View, addr: u16, spec: u16, val: u32) -> Result<(), Error> {
    // SAFETY: see above.
    unsafe { check_cmp(v, addr, spec, val) }
}

fn cmp(v: &View, width: u8, signed: bool, abs: bool, op: u8, imm: i32) -> Result<(), Error> {
    check(v, 0, spec(width, signed, abs, op), imm as u32)
}

#[test]
fn allowed_accepts_and_rejects() {
    let mut s = A4([1u8, 7]);
    let v = view_over(&mut s);
    // SAFETY: both bytes are one-byte units.
    assert!(unsafe { check_allowed(&v, 0, &[0, 1]) }.is_ok());
    assert!(matches!(
        unsafe { check_allowed(&v, 1, &[0, 1]) },
        Err(Error::Validation(ValidationKind::Enum))
    ));
}

#[test]
fn widen_signs_per_width() {
    let mut s = A4([0xFFu8, 0xFF, 0xFF, 0xFF]);
    let v = view_over(&mut s);
    // SAFETY: byte 0 of `A4` is aligned for every width.
    unsafe {
        assert_eq!(widen(&v, 0, 1, false), Ok(255));
        assert_eq!(widen(&v, 0, 1, true), Ok(-1));
        assert_eq!(widen(&v, 0, 2, false), Ok(65535));
        assert_eq!(widen(&v, 0, 2, true), Ok(-1));
        assert_eq!(widen(&v, 0, 4, true), Ok(-1));
    }
}

#[test]
fn cmp_ops_fold_correctly() {
    let mut s = A4(5i16.to_le_bytes());
    let v = view_over(&mut s);
    assert!(cmp(&v, 2, true, false, OP_LE, 5).is_ok());
    assert!(cmp(&v, 2, true, false, OP_LT, 5).is_err());
    assert!(cmp(&v, 2, true, false, OP_GE, 5).is_ok());
    assert!(cmp(&v, 2, true, false, OP_NE, 4).is_ok());
    assert!(cmp(&v, 2, true, false, OP_EQ, 4).is_err());
}

#[test]
fn cmp_reg_rhs_loads_same_width() {
    let mut s = A4([0u8; 4]);
    s.0[..2].copy_from_slice(&10i16.to_le_bytes());
    s.0[2..].copy_from_slice(&20i16.to_le_bytes());
    let v = view_over(&mut s);
    let reg = |op| check(&v, 0, spec(2, true, false, op) | SPEC_RHS_REG, 2);
    assert!(reg(OP_LE).is_ok());
    assert!(reg(OP_GT).is_err());
}

#[test]
fn abs_saturates_at_width_max() {
    // i8::MIN's plain abs would overflow; the pinned semantics saturate,
    // then clamp to the width's positive max.
    let mut s = A4([0x80u8]); // -128
    let v = view_over(&mut s);
    assert!(cmp(&v, 1, true, true, OP_LE, 127).is_ok());
    assert!(cmp(&v, 1, true, true, OP_GT, 126).is_ok());
    // i16::MIN likewise clamps to i16::MAX.
    let mut s = A4(i16::MIN.to_le_bytes());
    let v = view_over(&mut s);
    assert!(cmp(&v, 2, true, true, OP_EQ, i16::MAX as i32).is_ok());
}

#[test]
fn bits_requires_a_subset_of_the_mask() {
    let mut s = A4(0x01C5u16.to_le_bytes());
    let v = view_over(&mut s);
    assert!(cmp(&v, 2, false, false, OP_BITS, 0x01FF).is_ok());
    assert!(cmp(&v, 2, false, false, OP_BITS, 0x01C5).is_ok());
    assert!(cmp(&v, 2, false, false, OP_BITS, 0x00FF).is_err());
    let mut s = A4(0u16.to_le_bytes());
    let v = view_over(&mut s);
    assert!(cmp(&v, 2, false, false, OP_BITS, 0).is_ok());
}

#[test]
fn max_ones_caps_the_popcount() {
    let mut s = A4(0x003Fu16.to_le_bytes()); // 6 bits set
    let v = view_over(&mut s);
    assert!(cmp(&v, 2, false, false, OP_MAX_ONES, 6).is_ok());
    assert!(cmp(&v, 2, false, false, OP_MAX_ONES, 5).is_err());
    let mut s = A4(0u16.to_le_bytes());
    let v = view_over(&mut s);
    assert!(cmp(&v, 2, false, false, OP_MAX_ONES, 0).is_ok());
}

#[test]
fn overlay_is_visible_to_rules() {
    let mut s = A4([0u8, 0]);
    let pending = [0xFFu8, 0x7F]; // i16::MAX about to be committed
    // SAFETY: as `view_over`.
    let v = unsafe { View::new(s.0.as_mut_ptr(), 2, 0, &pending) };
    assert!(cmp(&v, 2, true, false, OP_GE, 1000).is_ok());
}

/// `OP_IN` against the `ge` + `le` pair it replaces: every value of an
/// i8 and a u8 field, every bound pair (immediate or register, inverted
/// included).
#[test]
fn within_matches_its_ge_le_pair() {
    let bounds = [-128i32, -127, -1, 0, 1, 5, 126, 127];
    // Miri runs every sixth value, which still crosses each bound.
    let step = if cfg!(miri) { 6 } else { 1 };
    for signed in [true, false] {
        for &lo in &bounds {
            for &hi in &bounds {
                for x in (0..=255u8).step_by(step) {
                    let mut s = A4([x, lo as u8, hi as u8]);
                    let v = view_over(&mut s);
                    let sp = |op| spec(1, signed, false, op);
                    let (lo_v, hi_v) = if signed {
                        (lo, hi)
                    } else {
                        (lo as u8 as i32, hi as u8 as i32)
                    };
                    let pair = check(&v, 0, sp(OP_GE), lo_v as u32)
                        .and_then(|_| check(&v, 0, sp(OP_LE), hi_v as u32));
                    let fused = check(&v, 0, sp(OP_IN), within(lo_v, hi_v));
                    assert_eq!(fused, pair, "imm x {x} [{lo_v}, {hi_v}]");
                    let pair = check(&v, 0, sp(OP_GE) | SPEC_RHS_REG, 1)
                        .and_then(|_| check(&v, 0, sp(OP_LE) | SPEC_RHS_REG, 2));
                    let fused = check(&v, 0, sp(OP_IN) | SPEC_RHS_REG | SPEC_HI_REG, within(1, 2));
                    assert_eq!(fused, pair, "reg x {x} [{lo}, {hi}]");
                    let pair = check(&v, 0, sp(OP_GE) | SPEC_RHS_REG, 1)
                        .and_then(|_| check(&v, 0, sp(OP_LE), hi_v as u32));
                    let fused = check(&v, 0, sp(OP_IN) | SPEC_RHS_REG, within(1, hi_v));
                    assert_eq!(fused, pair, "reg-imm x {x} [{lo}, {hi_v}]");
                    let pair = check(&v, 0, sp(OP_GE), lo_v as u32)
                        .and_then(|_| check(&v, 0, sp(OP_LE) | SPEC_RHS_REG, 2));
                    let fused = check(&v, 0, sp(OP_IN) | SPEC_HI_REG, within(lo_v, 2));
                    assert_eq!(fused, pair, "imm-reg x {x} [{lo_v}, {hi}]");
                }
            }
        }
    }
}

/// An off-pair rule passes where its compare holds, and where it fails
/// only while the field and its partner both read 0.
#[test]
fn off_pair_passes_the_all_zero_pair_alone() {
    let lt = spec(4, true, false, OP_LT) | SPEC_RHS_REG | SPEC_OFF_PAIR;
    let gt = spec(4, true, false, OP_GT) | SPEC_RHS_REG | SPEC_OFF_PAIR;
    let pair = |lo: i32, hi: i32| {
        let mut s = [0u8; 8];
        s[..4].copy_from_slice(&lo.to_le_bytes());
        s[4..].copy_from_slice(&hi.to_le_bytes());
        s
    };
    for (lo, hi, ok) in [
        (0, 0, true),
        (0, 500, true),
        (-5, 0, true),
        (0, -5, false),
        (5, 5, false),
        (500, 0, false),
    ] {
        let mut s = A4(pair(lo, hi));
        let v = view_over(&mut s);
        assert_eq!(check(&v, 0, lt, 4).is_ok(), ok, "[{lo}, {hi}] lo");
        assert_eq!(check(&v, 4, gt, 0).is_ok(), ok, "[{lo}, {hi}] hi");
    }
    // an immediate bound that excludes 0 still passes the all-zero pair
    let mut s = A4(pair(0, 0));
    let v = view_over(&mut s);
    let inside = spec(4, true, false, OP_IN) | SPEC_OFF_PAIR;
    assert!(check(&v, 0, inside, within(100, 200)).is_ok());
    assert!(check(&v, 0, inside & !SPEC_OFF_PAIR, within(100, 200)).is_err());
    let mut s = A4(pair(0, 7));
    let v = view_over(&mut s);
    assert!(check(&v, 0, inside, within(100, 200)).is_err());
}

// u16 @0, u8 @2, u8 @3, i32 @4, then one-byte units.
const UNITS: &[u32] = &[!(1 << 1) & !(0b1110 << 4)];

#[test]
fn one_unit_follows_the_unit_map() {
    assert!(one_unit(UNITS, 0, 2));
    assert!(one_unit(UNITS, 2, 1));
    assert!(one_unit(UNITS, 3, 1));
    assert!(one_unit(UNITS, 4, 4));
    assert!(one_unit(UNITS, 8, 1));
    for (lo, len) in [
        (0, 1),
        (1, 1),
        (0, 4),
        (2, 2),
        (3, 2),
        (4, 2),
        (6, 2),
        (5, 1),
        (8, 2),
    ] {
        assert!(!one_unit(UNITS, lo, len), "[{lo}, +{len})");
    }
    assert!(one_unit(&[], 9, 1));
    assert!(!one_unit(&[], 8, 2));
    assert!(!one_unit(UNITS, 0, 3));
}

#[test]
fn rule_units_pass_whole_fields() {
    let le = spec(2, false, false, OP_LE) | SPEC_RHS_REG;
    let pair = spec(4, true, false, OP_IN) | SPEC_RHS_REG | SPEC_HI_REG | SPEC_OFF_PAIR;
    // i32 at 8 and 12: the off pair of the rule at 8 is 12.
    let units = &[UNITS[0] & !(0b1110 << 8) & !(0b1110 << 12)];
    assert_rule_units(
        &[CmpRule {
            addr: 0,
            spec: le,
            val: 0,
        }],
        UNITS,
    );
    assert_rule_units(
        &[CmpRule {
            addr: 8,
            spec: pair,
            val: within(4, 12),
        }],
        units,
    );
}

#[test]
#[should_panic(expected = "register side")]
fn rule_units_refuse_a_register_of_another_width() {
    let le = spec(1, false, false, OP_LE) | SPEC_RHS_REG;
    assert_rule_units(
        &[CmpRule {
            addr: 2,
            spec: le,
            val: 0,
        }],
        UNITS,
    );
}

#[test]
#[should_panic(expected = "register side")]
fn rule_units_refuse_a_hi_bound_of_another_width() {
    let r#in = spec(2, false, false, OP_IN) | SPEC_HI_REG;
    assert_rule_units(
        &[CmpRule {
            addr: 0,
            spec: r#in,
            val: within(0, 4),
        }],
        UNITS,
    );
}

#[test]
#[should_panic(expected = "rule's field")]
fn rule_units_refuse_a_field_of_another_width() {
    let le = spec(2, false, false, OP_LE);
    assert_rule_units(
        &[CmpRule {
            addr: 2,
            spec: le,
            val: 0,
        }],
        UNITS,
    );
}

#[test]
#[should_panic(expected = "partner")]
fn rule_units_refuse_an_off_pair_partner_of_another_width() {
    let lt = spec(4, true, false, OP_LT) | SPEC_OFF_PAIR;
    assert_rule_units(
        &[CmpRule {
            addr: 4,
            spec: lt,
            val: 0,
        }],
        UNITS,
    );
}

#[test]
fn rule_constants_inside_the_field_type_pass() {
    assert_rule_const(255, 1, false, false, CONST_COMPARE);
    assert_rule_const(-128, 1, true, false, CONST_COMPARE);
    assert_rule_const(127, 1, true, true, CONST_COMPARE);
    assert_rule_const(i32::MIN as i128, 4, true, false, CONST_COMPARE);
    assert_rule_const(0xFFFF, 2, false, false, CONST_BITS);
    assert_rule_const(16, 2, false, false, CONST_MAX_ONES);
    // `abs` on an unsigned field changes nothing, so the derive passes
    // `abs = false` for it.
    assert_rule_const(200, 1, false, false, CONST_COMPARE);
}

#[test]
#[should_panic(expected = "does not fit the field's type")]
fn a_constant_past_an_unsigned_field_is_refused() {
    assert_rule_const(300, 1, false, false, CONST_COMPARE);
}

#[test]
#[should_panic(expected = "does not fit the field's type")]
fn a_negative_constant_on_an_unsigned_field_is_refused() {
    assert_rule_const(-1, 2, false, false, CONST_COMPARE);
}

#[test]
#[should_panic(expected = "does not fit the field's type")]
fn a_constant_past_a_signed_field_is_refused() {
    assert_rule_const(128, 1, true, false, CONST_COMPARE);
}

#[test]
#[should_panic(expected = "compares magnitudes")]
fn a_negative_constant_with_abs_is_refused() {
    assert_rule_const(-5, 1, true, true, CONST_COMPARE);
}

#[test]
#[should_panic(expected = "`bits` mask")]
fn a_mask_wider_than_the_field_is_refused() {
    assert_rule_const(0x100, 1, false, false, CONST_BITS);
}

#[test]
#[should_panic(expected = "`max_ones`")]
fn max_ones_past_the_bit_count_is_refused() {
    assert_rule_const(9, 1, false, false, CONST_MAX_ONES);
}

#[test]
fn within_packs_signed_halves() {
    assert_eq!(within(-8192, 8192), 0x2000_E000);
    assert_eq!(within(i16::MIN as i32, i16::MAX as i32), 0x7FFF_8000);
}

#[test]
#[should_panic(expected = "within bound must fit i16")]
fn within_rejects_a_bound_past_i16() {
    within(0, i16::MAX as i32 + 1);
}

// Rule-start tables: rules straddling chunk edges, duplicates, empty chunks;
// the walk must match a full overlap scan for every write.

const CHUNKED_SIZE: usize = 3 * RULE_CHUNK;

const fn cmp_at(addr: u16, width: u8) -> CmpRule {
    CmpRule {
        addr,
        spec: spec(width, false, false, OP_LE),
        val: 0,
    }
}

const CHUNKED_CMP: &[CmpRule] = &[
    cmp_at(2, 1),
    cmp_at(28, 4),
    cmp_at(30, 2),
    cmp_at(30, 4),
    cmp_at(31, 1),
    cmp_at(33, 2),
    cmp_at(90, 4),
];

const CHUNKED_ALLOWED: &[AllowedRule] = &[
    AllowedRule {
        addr: 0,
        allowed: &[0],
    },
    AllowedRule {
        addr: 31,
        allowed: &[1],
    },
    AllowedRule {
        addr: 32,
        allowed: &[2],
    },
    AllowedRule {
        addr: 95,
        allowed: &[3],
    },
];

const CHUNKED_CMP_FROM: [u8; 3] = cmp_from(CHUNKED_CMP);
const CHUNKED_ALLOWED_FROM: [u8; 3] = allowed_from(CHUNKED_ALLOWED);

struct Chunked;

// SAFETY: only the rule walk runs on it; nothing dereferences `base`.
unsafe impl RegisterMap for Chunked {
    const SIZE: usize = CHUNKED_SIZE;
    const WRITABLE: &'static [u32] = &[!0; 3];
    const CMP_RULES: &'static [CmpRule] = CHUNKED_CMP;
    const ALLOWED_RULES: &'static [AllowedRule] = CHUNKED_ALLOWED;
    const CMP_FROM: &'static [u8] = &CHUNKED_CMP_FROM;
    const ALLOWED_FROM: &'static [u8] = &CHUNKED_ALLOWED_FROM;
    fn base(&self) -> *mut u8 {
        core::ptr::null_mut()
    }
}

#[test]
fn rule_starts_skip_only_rules_ending_before_the_chunk() {
    assert_eq!(CHUNKED_CMP_FROM, [0, 3, 6]);
    assert_eq!(CHUNKED_ALLOWED_FROM, [0, 2, 3]);
}

#[test]
fn rule_walk_matches_a_full_overlap_scan() {
    for lo in 0..CHUNKED_SIZE {
        for hi in lo + 1..=CHUNKED_SIZE {
            let mut a = Vec::<u16>::new();
            let mut c = Vec::<(u16, u16)>::new();
            for_each_rule::<Chunked>(
                lo,
                hi,
                |r| {
                    a.push(r.addr);
                    Ok(())
                },
                |r| {
                    c.push((r.addr, r.spec));
                    Ok(())
                },
            )
            .unwrap();
            let want_a = CHUNKED_ALLOWED
                .iter()
                .filter(|r| (lo..hi).contains(&(r.addr as usize)))
                .map(|r| r.addr);
            let want_c = CHUNKED_CMP
                .iter()
                .filter(|r| (r.addr as usize) < hi && r.end() > lo)
                .map(|r| (r.addr, r.spec));
            assert!(a.iter().copied().eq(want_a), "allowed [{lo}, {hi})");
            assert!(c.iter().copied().eq(want_c), "cmp [{lo}, {hi})");
        }
    }
}

#[test]
fn the_allowed_walk_matches_a_full_scan() {
    for lo in 0..CHUNKED_SIZE {
        for hi in lo..=CHUNKED_SIZE {
            let got = allowed_rules_in::<Chunked>(lo, hi).map(|r| r.addr);
            let want = CHUNKED_ALLOWED
                .iter()
                .filter(|r| (lo..hi).contains(&(r.addr as usize)))
                .map(|r| r.addr);
            assert!(got.eq(want), "allowed [{lo}, {hi})");
        }
    }
}

#[test]
fn rule_walk_stops_at_the_first_error() {
    let mut seen = 0;
    let r = for_each_rule::<Chunked>(
        0,
        CHUNKED_SIZE,
        |_| Ok(()),
        |_| {
            seen += 1;
            Err(Error::Validation(ValidationKind::Compare))
        },
    );
    assert_eq!(r, Err(Error::Validation(ValidationKind::Compare)));
    assert_eq!(seen, 1);
}
