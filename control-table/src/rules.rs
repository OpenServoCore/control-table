// Shared field-rule bodies. The Block derive emits one call per rule instead
// of expanding the load/widen/compare sequence at every field site - the
// per-site cost is a handful of argument moves, and exactly one compare body
// exists no matter how many rules or shapes the table grows (width, sign,
// abs, and op arrive packed in a const-folded [`spec`] word; the runtime
// dispatch is a couple of compares on the write path). Widening and
// saturating-abs semantics are pinned here (carried over from the deleted
// rule interpreter) and unit-tested directly instead of per generated copy.

use crate::map::RegisterMap;
use crate::view::View;
use crate::{Error, ValidationKind};

pub const OP_LT: u8 = 0;
pub const OP_LE: u8 = 1;
pub const OP_GT: u8 = 2;
pub const OP_GE: u8 = 3;
pub const OP_EQ: u8 = 4;
pub const OP_NE: u8 = 5;
// Bitfield ops: `bits` = value is a subset of the rhs mask, `max_ones` =
// popcount cap. Both compare raw field bits (sign/abs never apply).
pub const OP_BITS: u8 = 6;
pub const OP_MAX_ONES: u8 = 7;
// Two-sided `lo <= value <= hi` in one rule: one field load where a `ge` +
// `le` pair pays two. Bounds packed by [`within`].
pub const OP_IN: u8 = 8;

// Field width in bytes, spec bits [2:0]: 1, 2 or 4.
pub const SPEC_WIDTH: u16 = 0x7;
// Off-pair bit in a spec word: the rule also passes while the field and
// its partner, the other half of the `2 x width`-aligned pair
// (`addr ^ width`), both read 0, a pair whose all-zero value means off.
pub const SPEC_OFF_PAIR: u16 = 1 << 3;
const SPEC_SIGNED: u16 = 1 << 4;
const SPEC_ABS: u16 = 1 << 5;

// Rhs flavor bit in a spec word: set = `val` names another register.
pub const SPEC_RHS_REG: u16 = 1 << 6; // must not collide: width [2:0], off pair 3, signed 4, abs 5, op [15:8]
// As [`SPEC_RHS_REG`] for an [`OP_IN`] rule's `hi` bound (`lo` takes
// `SPEC_RHS_REG`).
pub const SPEC_HI_REG: u16 = 1 << 7;

// One compare rule as flash data: `addr` is table-absolute after section
// concat, `spec` is `spec(..)` (possibly | SPEC_RHS_REG), `val` is the
// immediate's i32 bits or the RHS register's table-absolute address
// ([`within`] for `OP_IN`).
#[derive(Copy, Clone)]
pub struct CmpRule {
    pub addr: u16,
    pub spec: u16,
    pub val: u32,
}

impl CmpRule {
    // One past the field's last byte.
    pub const fn end(&self) -> usize {
        self.addr as usize + (self.spec & SPEC_WIDTH) as usize
    }
}

// One enum/bool rule as flash data (field width is always 1).
#[derive(Copy, Clone)]
pub struct AllowedRule {
    pub addr: u16,
    pub allowed: &'static [u8],
}

// Pack a compare rule's shape into one word: width in bits [2:0], signed at
// bit 4, abs at bit 5, op in bits [15:8]. Const-folded at every call site.
pub const fn spec(width: u8, signed: bool, abs: bool, op: u8) -> u16 {
    width as u16
        | if signed { SPEC_SIGNED } else { 0 }
        | if abs { SPEC_ABS } else { 0 }
        | (op as u16) << 8
}

// `OP_IN`'s `val`: `lo` in bits [15:0], `hi` in [31:16], each an immediate
// or a register address. A bound outside i16 fails the build.
pub const fn within(lo: i32, hi: i32) -> u32 {
    assert!(
        lo as i16 as i32 == lo && hi as i16 as i32 == hi,
        "within bound must fit i16; use a ge + le pair"
    );
    lo as u16 as u32 | (hi as u32) << 16
}

// What a compare constant is for, in [`assert_rule_const`].
pub const CONST_COMPARE: u8 = 0;
pub const CONST_BITS: u8 = 1;
pub const CONST_MAX_ONES: u8 = 2;

/// Fails the build when a rule's constant cannot be a value of the field it
/// guards. Such a rule would never fail, or would refuse every write, and
/// the descriptor would carry a bound the field cannot reach. The Block
/// derive calls it in a const context for every constant in a rule.
///
/// `width` is the field's size in bytes, 1, 2 or 4. With `abs` the rule
/// compares magnitudes, so the constant is one too.
pub const fn assert_rule_const(v: i128, width: usize, signed: bool, abs: bool, kind: u8) {
    let bits = 8 * width as u32;
    let unsigned_max = (1i128 << bits) - 1;
    let signed_max = (1i128 << (bits - 1)) - 1;
    match kind {
        CONST_BITS => assert!(
            v >= 0 && v <= unsigned_max,
            "a `bits` mask has a bit that the field does not have"
        ),
        CONST_MAX_ONES => assert!(
            v >= 0 && v <= bits as i128,
            "`max_ones` is negative or more than the number of bits in the field"
        ),
        _ if abs => assert!(
            v >= 0 && v <= signed_max,
            "with `abs` a rule compares magnitudes, so its constant must be from 0 to the field type's largest value"
        ),
        _ if signed => assert!(
            v >= -signed_max - 1 && v <= signed_max,
            "a compare constant does not fit the field's type"
        ),
        _ => assert!(
            v >= 0 && v <= unsigned_max,
            "a compare constant does not fit the field's type"
        ),
    }
}

/// Enum/bool rule: the candidate byte must be one of `allowed`.
///
/// # Safety
///
/// `addr` is a one-byte unit of the view's table, as
/// [`View::read_fixed`] requires.
#[inline(never)]
#[cfg_attr(feature = "fn-align", rustc_align(4))]
pub unsafe fn check_allowed(view: &View, addr: u16, allowed: &[u8]) -> Result<(), Error> {
    // SAFETY: forwarded.
    let b = unsafe { view.read_fixed(addr, 1)? };
    if allowed.contains(&b[0]) {
        Ok(())
    } else {
        Err(Error::Validation(ValidationKind::Enum))
    }
}

// Bits above a `width`-byte value in an i32: the shift that sign-extends
// it, and `i32::MAX >> width_shift` is the width's positive max.
const fn width_shift(width: u8) -> u32 {
    32u32.wrapping_sub(8 * width as u32)
}

// Load `[addr, addr+width)` widened to `i32` with per-width sign extension.
// `read_fixed` zero-pads past `width`, so only signed loads shift.
//
// Safety: as `View::read_fixed`.
unsafe fn widen(view: &View, addr: u16, width: u8, signed: bool) -> Result<i32, Error> {
    // SAFETY: forwarded.
    let x = u32::from_le_bytes(unsafe { view.read_fixed(addr, width as usize)? });
    let sh = width_shift(width);
    Ok(if signed {
        (x.wrapping_shl(sh) as i32).wrapping_shr(sh)
    } else {
        x as i32
    })
}

// A register RHS `v` widened like the field (SAME width + signedness,
// pinned), else the immediate `v`.
//
// Safety: with `reg`, as `View::read_fixed` at `v as u16`.
#[inline(always)]
unsafe fn rhs(view: &View, v: i32, reg: bool, width: u8, signed: bool) -> Result<i32, Error> {
    if reg {
        // SAFETY: forwarded.
        unsafe { widen(view, v as u16, width, signed) }
    } else {
        Ok(v)
    }
}

/// Compare rule `field op val`; `spec` comes from [`spec`]. With abs (never
/// on `OP_IN`), both sides take a saturating absolute value clamped to the
/// field width's positive max.
///
/// # Safety
///
/// The field at `addr`, each register bound and the off-pair partner are
/// one aligned unit of the rule's width, as [`View::read_fixed`] requires.
/// [`assert_rule_units`] checks this for a table's rules.
#[inline(never)]
#[cfg_attr(feature = "fn-align", rustc_align(4))]
pub unsafe fn check_cmp(view: &View, addr: u16, spec: u16, val: u32) -> Result<(), Error> {
    let width = (spec & SPEC_WIDTH) as u8;
    let signed = spec & SPEC_SIGNED != 0;
    // SAFETY (every load below): the caller makes each span the rule names
    // one aligned unit of `width`.
    let mut a = unsafe { widen(view, addr, width, signed)? };
    let op = (spec >> 8) as u8;
    let lo_reg = spec & SPEC_RHS_REG != 0;
    let ok = if op == OP_IN {
        let lo = unsafe { rhs(view, (val << 16) as i32 >> 16, lo_reg, width, signed)? };
        let hi = unsafe {
            rhs(
                view,
                val as i32 >> 16,
                spec & SPEC_HI_REG != 0,
                width,
                signed,
            )?
        };
        a >= lo && a <= hi
    } else {
        let mut r = unsafe { rhs(view, val as i32, lo_reg, width, signed)? };
        if spec & SPEC_ABS != 0 {
            let sat_max = i32::MAX.wrapping_shr(width_shift(width)) as u32;
            a = a.unsigned_abs().min(sat_max) as i32;
            r = r.unsigned_abs().min(sat_max) as i32;
        }
        match op {
            OP_LT => a < r,
            OP_LE => a <= r,
            OP_GT => a > r,
            OP_GE => a >= r,
            OP_EQ => a == r,
            OP_BITS => a as u32 & !(r as u32) == 0,
            OP_MAX_ONES => (a as u32).count_ones() <= r as u32,
            _ => a != r,
        }
    };
    if ok
        || spec & SPEC_OFF_PAIR != 0
            && a == 0
            && u32::from_le_bytes(unsafe { view.read_fixed(addr ^ width as u16, width as usize)? })
                == 0
    {
        Ok(())
    } else {
        Err(Error::Validation(ValidationKind::Compare))
    }
}

// `[lo, lo + len)` is exactly one unit of a `RegisterMap::UNIT_START` map,
// aligned for `len`. Bit 4 of the nibble stands for the next word's first
// byte, which always starts a unit.
const fn one_unit(units: &[u32], lo: usize, len: usize) -> bool {
    if !matches!(len, 1 | 2 | 4) || lo & (len - 1) != 0 {
        return false;
    }
    let word = lo & !3;
    let bits = if word / 32 < units.len() {
        units[word / 32]
    } else {
        !0
    };
    let nib = (bits >> (word % 32)) & 0xF;
    ((nib | 0x10) >> (lo & 3)) & ((2 << len) - 1) == (1 << len) | 1
}

/// Fails the build unless every span a compare rule reads is one aligned
/// unit of the rule's width in `unit_start`: the guarded field, each
/// register bound and the off-pair partner. The Table derive calls it in a
/// const context with the table's `CMP_RULES` and `UNIT_START`, so the
/// rule reads keep the contract of [`check_cmp`].
pub const fn assert_rule_units(rules: &[CmpRule], unit_start: &[u32]) {
    let mut i = 0;
    while i < rules.len() {
        let r = rules[i];
        let w = (r.spec & SPEC_WIDTH) as usize;
        assert!(
            one_unit(unit_start, r.addr as usize, w),
            "a compare rule's field is not one whole field of the rule's width"
        );
        let (lo, hi) = if (r.spec >> 8) as u8 == OP_IN {
            (r.val as u16, (r.val >> 16) as u16)
        } else {
            (r.val as u16, 0)
        };
        assert!(
            r.spec & SPEC_RHS_REG == 0 || one_unit(unit_start, lo as usize, w),
            "a compare rule's register side is not one field of the guarded field's width"
        );
        assert!(
            r.spec & SPEC_HI_REG == 0 || one_unit(unit_start, hi as usize, w),
            "a compare rule's register side is not one field of the guarded field's width"
        );
        assert!(
            r.spec & SPEC_OFF_PAIR == 0 || one_unit(unit_start, r.addr as usize ^ w, w),
            "an off-pair rule's partner is not one field of the guarded field's width"
        );
        i += 1;
    }
}

// Bytes of map per `*_FROM` entry.
#[doc(hidden)]
pub const RULE_CHUNK: usize = 32;

// A map's `CMP_FROM`: entry `k` is the first rule that ends past byte
// `k * RULE_CHUNK`, so no earlier rule can overlap a write starting in chunk
// `k`. Const-evaluated by the Table derive's generated code.
#[doc(hidden)]
pub const fn cmp_from<const N: usize>(rules: &[CmpRule]) -> [u8; N] {
    assert!(rules.len() <= u8::MAX as usize, "rule index must fit a u8");
    let mut i = 1;
    while i < rules.len() {
        assert!(
            rules[i - 1].addr <= rules[i].addr,
            "rules must be address-ordered"
        );
        i += 1;
    }
    let mut out = [0u8; N];
    let mut k = 0;
    while k < N {
        let mut i = 0;
        while i < rules.len() && rules[i].end() <= k * RULE_CHUNK {
            i += 1;
        }
        out[k] = i as u8;
        k += 1;
    }
    out
}

// `cmp_from` for the one-byte enum/bool rules; used by the Table derive's
// generated code.
#[doc(hidden)]
pub const fn allowed_from<const N: usize>(rules: &[AllowedRule]) -> [u8; N] {
    assert!(
        rules.len() <= u8::MAX as usize,
        "more than 255 host-writable bool or enum bytes: each one, array elements included, takes one of the table's 255 allowed rules"
    );
    let mut i = 1;
    while i < rules.len() {
        assert!(
            rules[i - 1].addr <= rules[i].addr,
            "rules must be address-ordered"
        );
        i += 1;
    }
    let mut out = [0u8; N];
    let mut k = 0;
    while k < N {
        let mut i = 0;
        while i < rules.len() && (rules[i].addr as usize) < k * RULE_CHUNK {
            i += 1;
        }
        out[k] = i as u8;
        k += 1;
    }
    out
}

// The enum/bool rules whose byte lies in `[lo, hi)`, in address order. The
// walk starts at the `ALLOWED_FROM` entry for `lo`, like `for_each_rule`.
pub fn allowed_rules_in<M: RegisterMap + ?Sized>(
    lo: usize,
    hi: usize,
) -> impl Iterator<Item = &'static AllowedRule> {
    let from = M::ALLOWED_FROM
        .get(lo / RULE_CHUNK)
        .map_or(0, |&i| i as usize);
    M::ALLOWED_RULES
        .get(from..)
        .unwrap_or(&[])
        .iter()
        .take_while(move |r| (r.addr as usize) < hi)
        .filter(move |r| r.addr as usize >= lo)
}

// Run `allowed` on every enum/bool rule, then `cmp` on every compare rule,
// that overlaps `[lo, hi)`, each in address order; the first error stops
// the walk. Each walk starts at its `*_FROM` entry for `lo` and stops at
// the first rule past `hi`. The write check's rule walk, public for tests
// that pin a derived table's rule set.
#[doc(hidden)]
#[inline(always)]
pub fn for_each_rule<M: RegisterMap + ?Sized>(
    lo: usize,
    hi: usize,
    mut allowed: impl FnMut(&AllowedRule) -> Result<(), Error>,
    mut cmp: impl FnMut(&CmpRule) -> Result<(), Error>,
) -> Result<(), Error> {
    let chunk = lo / RULE_CHUNK;
    let from = M::ALLOWED_FROM.get(chunk).map_or(0, |&i| i as usize);
    for r in M::ALLOWED_RULES.get(from..).unwrap_or(&[]) {
        if r.addr as usize >= hi {
            break;
        }
        if r.addr as usize >= lo {
            allowed(r)?;
        }
    }
    let from = M::CMP_FROM.get(chunk).map_or(0, |&i| i as usize);
    for r in M::CMP_RULES.get(from..).unwrap_or(&[]) {
        if r.addr as usize >= hi {
            break;
        }
        if r.end() > lo {
            cmp(r)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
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
                        let fused =
                            check(&v, 0, sp(OP_IN) | SPEC_RHS_REG | SPEC_HI_REG, within(1, 2));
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
}
