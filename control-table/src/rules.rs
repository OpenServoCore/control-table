// The bodies of the field rules. The Block derive emits one call per rule, so
// the table has one compare body however many rules it holds. Width, sign,
// abs and the operator arrive packed in a [`spec`] word that is a constant at
// each call.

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

// Whether `b` is one of `allowed`, with a plain loop. `<[u8]>::contains` goes
// through the standard library's `memchr`, which is over 200 bytes of code
// for a list of a few bytes.
#[inline(always)]
#[allow(clippy::manual_contains)]
pub(crate) fn is_allowed(allowed: &[u8], b: u8) -> bool {
    allowed.iter().any(|&a| a == b)
}

/// Enum/bool rule: the candidate byte must be one of `allowed`.
///
/// # Safety
///
/// `addr` is a one-byte unit of the view's table, as
/// [`View::read_fixed`] requires.
#[inline(never)]
pub unsafe fn check_allowed(view: &View, addr: u16, allowed: &[u8]) -> Result<(), Error> {
    // SAFETY: forwarded.
    let b = unsafe { view.read_fixed(addr, 1)? };
    if is_allowed(allowed, b[0]) {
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
mod tests;
