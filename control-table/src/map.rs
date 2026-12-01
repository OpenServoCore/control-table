use crate::Error;
use crate::rules;
use crate::stage::StagedWrites;

use core::sync::atomic::{AtomicU8, AtomicU16, AtomicU32, Ordering::Relaxed};

// Hand-implemented in this crate's tests; the Table derive implements it for
// the generated cell.
/// The layout of a register map. That is its size, which bytes the host may
/// write, its sections and its rules.
///
/// The [`Table`](crate::Table) derive implements this for the generated
/// `<Table>Cell`, and every `RegisterMap` gets the byte methods of
/// [`RegisterFile`]. Use it to read the layout, for example
/// `<RegsCell as RegisterMap>::SIZE`.
///
/// # Safety
///
/// Only the Table derive implements it. [`RegisterFile`] trusts every item:
/// [`base`](Self::base) returns a non-null pointer to `SIZE` bytes that stay
/// valid for as long as `&self` and that can be written through `&self`, the
/// constants describe those bytes, every `bool` and enum byte the host may
/// write has its rule, and the hidden unit map names the width every typed
/// access of each byte uses, each unit aligned for its width at `base`.
/// Every rule names whole units: each byte an allowed rule checks, and each
/// field a compare rule reads, is one unit of the rule's width.
pub unsafe trait RegisterMap {
    /// Size of the register map in bytes.
    const SIZE: usize;
    /// Which bytes the host may write, one bit per byte. Bit `i % 32` of word
    /// `i / 32` is set when byte `i` is writable. The length is
    /// `SIZE.div_ceil(32)`.
    const WRITABLE: &'static [u32];
    /// The table's sections, sorted by base address, not overlapping.
    const SECTIONS: &'static [SectionMeta];
    // Every compare rule, address-ordered (table-absolute addresses).
    #[doc(hidden)]
    const CMP_RULES: &'static [rules::CmpRule] = &[];
    // Every enum/bool rule, address-ordered.
    #[doc(hidden)]
    const ALLOWED_RULES: &'static [rules::AllowedRule] = &[];
    // Per `RULE_CHUNK` bytes, the first `CMP_RULES` index a write starting
    // there can overlap (`cmp_from`). Empty scans from the first rule.
    #[doc(hidden)]
    const CMP_FROM: &'static [u8] = &[];
    // As `CMP_FROM`, into `ALLOWED_RULES` (`allowed_from`).
    #[doc(hidden)]
    const ALLOWED_FROM: &'static [u8] = &[];
    // One bit per byte, laid out like `WRITABLE`, set where a unit starts: a
    // field of up to 4 bytes is one unit, an array one unit per element, a
    // wider field one per 4 bytes. Units are 1, 2 or 4 bytes, naturally
    // aligned, and never cross a 4-aligned address; the bits of the bytes
    // past `SIZE` up to the next multiple of 4 are set. A missing word reads
    // as all set (one unit per byte).
    #[doc(hidden)]
    const UNIT_START: &'static [u32] = &[];
    /// Pointer to byte 0 of the register map.
    ///
    /// Reading or writing through it is `unsafe`: make a reference only while
    /// no other context can touch the table, and access a field another
    /// context stores with one load or store of the field's width.
    fn base(&self) -> *mut u8;
}

/// Where one section sits in the register map. See [`RegisterMap::SECTIONS`].
pub struct SectionMeta {
    /// Address of the section's first byte.
    pub base: u16,
    /// Size of the section in bytes, from `#[ct_section(size = ...)]`.
    pub size: u16,
}

// Bytes of map per `*_FROM` entry.
#[doc(hidden)]
pub const RULE_CHUNK: usize = 32;

// A map's `CMP_FROM`: entry `k` is the first rule that ends past byte
// `k * RULE_CHUNK`, so no earlier rule can overlap a write starting in chunk
// `k`. Const-evaluated by the Table derive's generated code.
#[doc(hidden)]
pub const fn cmp_from<const N: usize>(rules: &[rules::CmpRule]) -> [u8; N] {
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
pub const fn allowed_from<const N: usize>(rules: &[rules::AllowedRule]) -> [u8; N] {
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
    mut allowed: impl FnMut(&rules::AllowedRule) -> Result<(), Error>,
    mut cmp: impl FnMut(&rules::CmpRule) -> Result<(), Error>,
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

// Live base pointer + size plus one pending overlay, so a check sees the value
// about to be committed on top of live storage. The overlay is up to two
// contiguous ranges, `o2` logically following `o1` at `overlay_addr + o1.len()`,
// because a write read out of a ring buffer arrives as head + tail when it
// wraps at the ring seam (`o2` empty otherwise). What the rule bodies in
// `rules` read through; public for the derive's generated code and for tests.
//
// `read_fixed` loads through `base`, so `new` / `new_split` are `unsafe`.
#[doc(hidden)]
pub struct View<'a> {
    base: *const u8,
    size: usize,
    overlay_addr: u16,
    o1: &'a [u8],
    o2: &'a [u8],
}

impl<'a> View<'a> {
    /// A view over `[base, base+size)` with one pending overlay of `overlay`
    /// bytes starting at `overlay_addr`.
    ///
    /// # Safety
    ///
    /// `base` points to `size` bytes that stay valid for reads and writes for
    /// as long as the view. [`read_fixed`](View::read_fixed) loads them with
    /// atomic loads, which `AtomicU8::from_ptr` requires of the pointer.
    pub unsafe fn new(
        base: *const u8,
        size: usize,
        overlay_addr: u16,
        overlay: &'a [u8],
    ) -> View<'a> {
        // SAFETY: forwarded.
        unsafe { View::new_split(base, size, overlay_addr, overlay, &[]) }
    }

    /// As `new` but with the overlay split across the ring seam: `o1` starts
    /// at `overlay_addr`, `o2` continues at `overlay_addr + o1.len()`.
    ///
    /// # Safety
    ///
    /// As [`View::new`].
    pub unsafe fn new_split(
        base: *const u8,
        size: usize,
        overlay_addr: u16,
        o1: &'a [u8],
        o2: &'a [u8],
    ) -> View<'a> {
        View {
            base,
            size,
            overlay_addr,
            o1,
            o2,
        }
    }

    /// Loads the unit `[addr, addr+len)` as little-endian bytes, zero past
    /// `len`, with the pending overlay laid over the live bytes it covers.
    /// A unit the overlay misses is one atomic load of `len` bytes, one it
    /// covers in part is that load with the overlay's bytes laid over it.
    ///
    /// # Errors
    ///
    /// [`Error::OutOfRange`] when the unit leaves the view.
    ///
    /// # Safety
    ///
    /// `len` is 1, 2 or 4, and `[addr, addr+len)` is one aligned unit of the
    /// table: `base + addr` is aligned for `len`, and every other access to
    /// those bytes that can race this one is an atomic access of `len` bytes
    /// at `addr`.
    // Outlined: inlining at the rule-body sites gained no speed for more
    // code, the cost is the loads, not the call.
    #[inline(never)]
    #[cfg_attr(feature = "fn-align", rustc_align(4))]
    pub unsafe fn read_fixed(&self, addr: u16, len: usize) -> Result<[u8; 4], Error> {
        let lo = addr as usize;
        let hi = match lo.checked_add(len) {
            Some(h) => h,
            None => return Err(Error::OutOfRange),
        };
        if hi > self.size {
            return Err(Error::OutOfRange);
        }
        let o_lo = self.overlay_addr as usize;
        let split = o_lo + self.o1.len();
        let o_hi = split + self.o2.len();
        if hi <= o_lo || lo >= o_hi {
            // SAFETY: `hi <= size`, and the caller makes `[lo, hi)` one
            // aligned unit.
            return Ok(unsafe { load_unit(self.base.add(lo).cast_mut(), len) });
        }
        if lo >= o_lo && hi <= split {
            // SAFETY: `[lo, hi)` lies inside `[o_lo, split)`, so the offset
            // span is in `o1`.
            return Ok(unsafe { load_le4(self.o1.as_ptr().add(lo - o_lo), len) });
        }
        // SAFETY: as the first load.
        Ok(unsafe { self.read_mixed(lo, len, o_lo, split, o_hi) })
    }

    /// A unit the overlay covers in part, or across the seam: the live unit
    /// loaded whole, the overlay's bytes laid over it.
    ///
    /// # Safety
    ///
    /// As [`View::read_fixed`], bounds checked there.
    #[cold]
    #[cfg_attr(feature = "fn-align", rustc_align(4))]
    unsafe fn read_mixed(
        &self,
        lo: usize,
        len: usize,
        o_lo: usize,
        split: usize,
        o_hi: usize,
    ) -> [u8; 4] {
        // SAFETY: forwarded.
        let mut out = unsafe { load_unit(self.base.add(lo).cast_mut(), len) };
        let mut a = lo.max(o_lo);
        let end = (lo + len).min(o_hi);
        while a < end {
            let b = if a < split {
                self.o1.get(a - o_lo)
            } else {
                self.o2.get(a - split)
            };
            if let (Some(slot), Some(b)) = (out.get_mut(a - lo), b) {
                *slot = *b;
            }
            a += 1;
        }
        out
    }
}

/// Load `len` bytes (capped at 4) from `p` into a zero-padded `[u8; 4]` with
/// unrolled byte loads - no per-byte range compares.
///
/// # Safety
/// `p` must be valid for `len.min(4)` byte reads.
unsafe fn load_le4(p: *const u8, len: usize) -> [u8; 4] {
    let mut out = [0u8; 4];
    // SAFETY: caller guarantees `len.min(4)` readable bytes at `p`.
    unsafe {
        match len {
            4.. => out = p.cast::<[u8; 4]>().read_unaligned(),
            2 => out[..2].copy_from_slice(&p.cast::<[u8; 2]>().read_unaligned()),
            1 => out[0] = p.read(),
            3 => {
                out[..2].copy_from_slice(&p.cast::<[u8; 2]>().read_unaligned());
                out[2] = p.add(2).read();
            }
            0 => {}
        }
    }
    out
}

/// Validate `[addr, addr+o1.len()+o2.len())` against the flat map: bounds ->
/// writable mask -> rules, in that precedence. The view is live storage
/// plus this op's `o1`/`o2` overlay only (previously staged entries are not
/// visible). `o2` continues after `o1` at the ring seam; it is empty for a
/// contiguous write.
fn validate<M: RegisterMap + ?Sized>(m: &M, addr: u16, o1: &[u8], o2: &[u8]) -> Result<(), Error> {
    let total = o1.len() + o2.len();
    if total == 0 {
        return Ok(());
    }
    let lo = addr as usize;
    let hi = match lo.checked_add(total) {
        Some(h) => h,
        None => return Err(Error::OutOfRange),
    };
    if hi > M::SIZE {
        return Err(Error::OutOfRange);
    }
    // Writable-mask check a word at a time: interior words must equal `!0`; the
    // (up to two) edge words test only their covered bit-spans. `src` is non-
    // empty here, so `hi - 1` never underflows.
    let first = lo / 32;
    let last = (hi - 1) / 32;
    for wi in first..=last {
        let word_lo = wi * 32;
        let start_bit = lo.saturating_sub(word_lo);
        let end_bit = (hi - word_lo).min(32);
        // u32 shifts only - a runtime u64 shift is an __ashldi3 libcall on
        // RV32E. `start_bit < 32` always; branch on the one amount that would
        // overflow a u32 shift.
        let covered = if end_bit == 32 {
            !0u32
        } else {
            (1u32 << end_bit) - 1
        };
        let mask = covered & !((1u32 << start_bit) - 1);
        let w = M::WRITABLE.get(wi).copied().unwrap_or(0);
        if (w & mask) != mask {
            return Err(Error::AccessError);
        }
    }

    // SAFETY: `RegisterMap` promises `SIZE` bytes at `base` for `&m`, valid
    // for reads and writes.
    let view = unsafe { View::new_split(m.base() as *const u8, M::SIZE, addr, o1, o2) };
    // SAFETY (both rules): `RegisterMap` promises every rule names whole
    // units, and every typed access and every store of the safe byte path
    // uses those units.
    for_each_rule::<M>(
        lo,
        hi,
        |r| unsafe { rules::check_allowed(&view, r.addr, r.allowed) },
        |r| unsafe { rules::check_cmp(&view, r.addr, r.spec, r.val) },
    )
}

/// Copy `head` then `tail` to `dst`, one store per naturally aligned unit:
/// 4 bytes while `dst` is 4-aligned with 4 left, else 2 while 2-aligned with
/// 2 left, else 1. Every table field is naturally aligned, so a reader that
/// preempts the copy (an interrupt handler, say) sees each field all-old or
/// all-new; two fields can still disagree, as when a commit lands between
/// two of the reader's own loads.
///
/// # Safety
/// `dst` must be valid for `head.len() + tail.len()` byte writes.
#[inline(never)]
#[cfg_attr(feature = "fn-align", rustc_align(4))]
unsafe fn store_units(dst: *mut u8, head: &[u8], tail: &[u8]) {
    if !tail.is_empty() {
        // SAFETY: forwarded.
        return unsafe { store_seam(dst, head, tail) };
    }
    copy_run(dst as usize, head, &mut |i, u, w| {
        // SAFETY: caller guarantees the span; `copy_run` picks `w` so the
        // unit is aligned for its width. Volatile keeps it one store.
        unsafe {
            let p = dst.add(i);
            match w {
                4 => p.cast::<u32>().write_volatile(u32::from_ne_bytes(u)),
                2 => p
                    .cast::<u16>()
                    .write_volatile(u16::from_ne_bytes([u[0], u[1]])),
                _ => p.write_volatile(u[0]),
            }
        }
    });
}

/// [`store_units`] split at the ring seam: the covered bytes of the aligned
/// word holding the seam are gathered on the stack, so a unit straddling the
/// seam still lands whole. Units never cross a 4-aligned address, so each of
/// the three runs splits into the units the whole copy would.
///
/// # Safety
/// As [`store_units`].
#[cold]
#[inline(never)]
#[cfg_attr(feature = "fn-align", rustc_align(4))]
unsafe fn store_seam(dst: *mut u8, head: &[u8], tail: &[u8]) {
    let mut word = [0u8; 4];
    let (pre, n, post) = seam_split(dst as usize, head, tail, &mut word);
    // SAFETY: `pre`, the `n` gathered bytes and `post` tile the copy in order.
    unsafe {
        store_units(dst, pre, &[]);
        store_units(dst.add(pre.len()), word.get(..n).unwrap_or(&[]), &[]);
        store_units(dst.add(pre.len() + n), post, &[]);
    }
}

/// The seam split of [`store_seam`]: `head` before the seam's aligned word,
/// the count of that word's covered bytes (gathered into `word`), and `tail`
/// after it.
#[inline(always)]
fn seam_split<'a>(
    dst: usize,
    head: &'a [u8],
    tail: &'a [u8],
    word: &mut [u8; 4],
) -> (&'a [u8], usize, &'a [u8]) {
    let off = (dst + head.len()) & 3;
    let (pre, lead) = head
        .split_at_checked(head.len() - off.min(head.len()))
        .unwrap_or((head, &[]));
    let (trail, post) = tail
        .split_at_checked((4 - off).min(tail.len()))
        .unwrap_or((tail, &[]));
    for (b, s) in word.iter_mut().zip(lead.iter().chain(trail)) {
        *b = *s;
    }
    (pre, lead.len() + trail.len(), post)
}

/// One contiguous run of [`store_units`]: hand each unit to
/// `store(offset, bytes, width)` in address order; `dst` is the run's first
/// address.
#[inline(always)]
fn copy_run(dst: usize, src: &[u8], store: &mut impl FnMut(usize, [u8; 4], usize)) {
    let mut rest = src;
    let mut i = 0;
    if dst & 1 != 0
        && let [a, r @ ..] = rest
    {
        store(i, [*a, 0, 0, 0], 1);
        rest = r;
        i += 1;
    }
    if (dst + i) & 2 != 0
        && let [a, b, r @ ..] = rest
    {
        store(i, [*a, *b, 0, 0], 2);
        rest = r;
        i += 2;
    }
    while let [a, b, c, d, r @ ..] = rest {
        store(i, [*a, *b, *c, *d], 4);
        rest = r;
        i += 4;
    }
    if let [a, b, r @ ..] = rest {
        store(i, [*a, *b, 0, 0], 2);
        rest = r;
        i += 2;
    }
    if let [a] = rest {
        store(i, [*a, 0, 0, 0], 1);
    }
}

/// The width of one unit of a field of type `T`: its alignment, capped at
/// 4. A field of up to 4 bytes is one unit, an array one per element, a
/// wider field one per 4 bytes. Used by the derives for `UNIT_START`.
#[doc(hidden)]
pub const fn unit_width<T>() -> usize {
    let a = align_of::<T>();
    if a < 4 { a } else { 4 }
}

/// Loads a field of any table type, one atomic load per unit.
///
/// # Safety
///
/// `p` points to a `T` inside a table, from the cell's `UnsafeCell`, and
/// aligned for `T`. The bytes form a valid `T` whatever another context
/// stores: true for every block field type, since the write checks keep
/// `bool` and enum bytes valid.
#[doc(hidden)]
#[inline(always)]
pub unsafe fn load_field<T>(p: *mut T) -> T {
    if size_of::<T>() == 1 {
        // `transmute_copy` keeps a `bool` or enum's value range visible to the
        // optimizer; the byte copy below loses it, at two instructions per
        // `bool` test.
        // SAFETY: as below, one byte.
        return unsafe {
            core::mem::transmute_copy::<u8, T>(&AtomicU8::from_ptr(p.cast()).load(Relaxed))
        };
    }
    let mut out = core::mem::MaybeUninit::<T>::uninit();
    let src = p.cast::<u8>();
    let dst = out.as_mut_ptr().cast::<u8>();
    let w = unit_width::<T>();
    let mut i = 0;
    while i < size_of::<T>() {
        // SAFETY: `i + w <= size_of::<T>()` (the size is a multiple of the
        // alignment), both sides aligned for `w`.
        unsafe {
            let (s, d) = (src.add(i), dst.add(i));
            match w {
                4 => d
                    .cast::<u32>()
                    .write(AtomicU32::from_ptr(s.cast()).load(Relaxed)),
                2 => d
                    .cast::<u16>()
                    .write(AtomicU16::from_ptr(s.cast()).load(Relaxed)),
                _ => d.write(AtomicU8::from_ptr(s).load(Relaxed)),
            }
        }
        i += w;
    }
    // SAFETY: every byte was written above, and the caller promises they
    // form a valid `T`.
    unsafe { out.assume_init() }
}

/// Stores a [`Scalar`](crate::Scalar) field with one atomic store.
///
/// # Safety
///
/// `p` points to a `T` inside a table, from the cell's `UnsafeCell`, and
/// aligned for `T`.
#[doc(hidden)]
#[inline(always)]
pub unsafe fn store_field<T: crate::Scalar>(p: *mut T, v: T) {
    let v = core::mem::MaybeUninit::new(v);
    let src = v.as_ptr().cast::<u8>();
    let dst = p.cast::<u8>();
    let w = unit_width::<T>();
    let mut i = 0;
    while i < size_of::<T>() {
        // SAFETY: as `load_field`; a `Scalar` has no padding, so every source
        // byte is initialized.
        unsafe {
            let (s, d) = (src.add(i), dst.add(i));
            match w {
                4 => AtomicU32::from_ptr(d.cast()).store(s.cast::<u32>().read(), Relaxed),
                2 => AtomicU16::from_ptr(d.cast()).store(s.cast::<u16>().read(), Relaxed),
                _ => AtomicU8::from_ptr(d).store(s.read(), Relaxed),
            }
        }
        i += w;
    }
}

/// The unit start bits of the aligned word at table address `word`.
#[inline(always)]
fn unit_nibble(units: &[u32], word: usize) -> u32 {
    (units.get(word / 32).copied().unwrap_or(!0) >> (word % 32)) & 0xF
}

/// The unit holding byte `off` of an aligned word whose start bits are `nib`,
/// as (first byte, width). Every answer is aligned for its width and holds
/// byte `off`, whatever `nib` is.
#[inline(always)]
fn unit_of(nib: u32, off: usize) -> (usize, usize) {
    if nib == 1 {
        (0, 4)
    } else if off < 2 {
        if nib & 2 != 0 { (off, 1) } else { (0, 2) }
    } else if nib & 8 != 0 {
        (off, 1)
    } else {
        (2, 2)
    }
}

/// Walks the units `[lo, lo + len)` touches, in address order:
/// `f(unit start, width, unit bytes before the span, unit bytes covered)`.
#[inline(always)]
fn plan_run(units: &[u32], lo: usize, len: usize, mut f: impl FnMut(usize, usize, usize, usize)) {
    let hi = lo + len;
    let mut a = lo;
    while a < hi {
        let word = a & !3;
        let (first, w) = unit_of(unit_nibble(units, word), a & 3);
        let u = word + first;
        let end = u + w;
        f(u, w, a - u, end.min(hi) - a);
        a = end;
    }
}

/// # Safety
/// `p` is aligned for `w` and valid for `w` bytes, from the cell.
#[inline(always)]
unsafe fn load_unit(p: *mut u8, w: usize) -> [u8; 4] {
    // SAFETY: forwarded.
    unsafe {
        match w {
            4 => AtomicU32::from_ptr(p.cast()).load(Relaxed).to_ne_bytes(),
            2 => {
                let h = AtomicU16::from_ptr(p.cast()).load(Relaxed).to_ne_bytes();
                [h[0], h[1], 0, 0]
            }
            _ => [AtomicU8::from_ptr(p).load(Relaxed), 0, 0, 0],
        }
    }
}

/// # Safety
/// As [`load_unit`].
#[inline(always)]
unsafe fn store_unit(p: *mut u8, w: usize, v: [u8; 4]) {
    // SAFETY: forwarded.
    unsafe {
        match w {
            4 => AtomicU32::from_ptr(p.cast()).store(u32::from_ne_bytes(v), Relaxed),
            2 => AtomicU16::from_ptr(p.cast()).store(u16::from_ne_bytes([v[0], v[1]]), Relaxed),
            _ => AtomicU8::from_ptr(p).store(v[0], Relaxed),
        }
    }
}

/// A unit the span covers in part: load it, lay the `n` covered bytes over it
/// from byte `skip`, store it whole. Returns the rest of `src`.
///
/// # Safety
/// As [`load_unit`].
#[cold]
#[inline(never)]
unsafe fn merge_unit(p: *mut u8, w: usize, skip: usize, n: usize, src: &[u8]) -> &[u8] {
    // SAFETY: forwarded.
    let mut v = unsafe { load_unit(p, w) };
    let mut rest = src;
    // A fixed trip count unrolls; a copy loop of unknown count compiles to a
    // `memcpy` call.
    for k in 0..4 {
        if k < n
            && let (Some(d), [b, r @ ..]) = (v.get_mut(skip + k), rest)
        {
            *d = *b;
            rest = r;
        }
    }
    // SAFETY: forwarded.
    unsafe { store_unit(p, w, v) };
    rest
}

/// Stores `src` at table address `lo`, one atomic store per unit of the
/// field it lands in.
///
/// # Safety
/// `lo + src.len() <= SIZE` of the map `base` and `units` come from.
#[inline(never)]
#[cfg_attr(feature = "fn-align", rustc_align(4))]
unsafe fn store_run(base: *mut u8, units: &[u32], lo: usize, src: &[u8]) {
    let mut rest = src;
    plan_run(units, lo, src.len(), |u, w, skip, n| {
        // SAFETY: the unit holds a byte of the span, inside the map, and is
        // aligned for its width (`RegisterMap::UNIT_START`).
        let p = unsafe { base.add(u) };
        // SAFETY: as above.
        unsafe {
            match (n == w, w, rest) {
                (true, 4, [a, b, c, d, r @ ..]) => {
                    store_unit(p, 4, [*a, *b, *c, *d]);
                    rest = r;
                }
                (true, 2, [a, b, r @ ..]) => {
                    store_unit(p, 2, [*a, *b, 0, 0]);
                    rest = r;
                }
                (true, 1, [a, r @ ..]) => {
                    store_unit(p, 1, [*a, 0, 0, 0]);
                    rest = r;
                }
                _ => rest = merge_unit(p, w, skip, n, rest),
            }
        }
    });
}

/// [`store_run`] for `head` then `tail`. The aligned word holding the seam
/// is gathered on the stack, so a unit across the seam lands in one store.
/// Units never cross a 4-aligned address, so the three runs split no unit.
///
/// # Safety
/// `lo + head.len() + tail.len() <= SIZE`, as [`store_run`].
unsafe fn store_fields(base: *mut u8, units: &[u32], lo: usize, head: &[u8], tail: &[u8]) {
    // SAFETY (all three runs): `pre`, the gathered bytes and `post` tile the
    // span in order.
    if tail.is_empty() {
        return unsafe { store_run(base, units, lo, head) };
    }
    let mut word = [0u8; 4];
    let (pre, n, post) = seam_split(lo, head, tail, &mut word);
    unsafe {
        store_run(base, units, lo, pre);
        store_run(base, units, lo + pre.len(), word.get(..n).unwrap_or(&[]));
        store_run(base, units, lo + pre.len() + n, post);
    }
}

/// Copies the table bytes at `lo` into `dst`, one atomic load per unit.
///
/// # Safety
/// `lo + dst.len() <= SIZE` of the map `base` and `units` come from.
#[inline(never)]
#[cfg_attr(feature = "fn-align", rustc_align(4))]
unsafe fn read_fields(base: *mut u8, units: &[u32], lo: usize, dst: &mut [u8]) {
    let len = dst.len();
    let mut rest = dst;
    plan_run(units, lo, len, |u, w, skip, n| {
        // SAFETY: as in `store_run`.
        let v = unsafe { load_unit(base.add(u), w) };
        match (n == w, w, core::mem::take(&mut rest)) {
            (true, 4, [a, b, c, d, r @ ..]) => {
                [*a, *b, *c, *d] = v;
                rest = r;
            }
            (true, 2, [a, b, r @ ..]) => {
                [*a, *b] = [v[0], v[1]];
                rest = r;
            }
            (true, 1, [a, r @ ..]) => {
                *a = v[0];
                rest = r;
            }
            (_, _, r) => rest = copy_part(v, skip, n, r),
        }
    });
}

/// The `n` bytes of a loaded unit from byte `skip` into `dst`; returns the
/// rest of `dst`.
#[cold]
#[inline(never)]
fn copy_part(v: [u8; 4], skip: usize, n: usize, dst: &mut [u8]) -> &mut [u8] {
    // `skip <= 3`: the shift stays under 32.
    let b = (u32::from_le_bytes(v) >> (8 * skip)).to_le_bytes();
    let (now, rest) = match dst.split_at_mut_checked(n.min(dst.len())) {
        Some(parts) => parts,
        None => (&mut [][..], &mut [][..]),
    };
    match now {
        [x] => *x = b[0],
        [x, y] => [*x, *y] = [b[0], b[1]],
        [x, y, z] => [*x, *y, *z] = [b[0], b[1], b[2]],
        [x, y, z, t, ..] => [*x, *y, *z, *t] = b,
        [] => {}
    }
    rest
}

/// Read and write a register map by address and length, the way a host does.
///
/// Every [`RegisterMap`] implements this, so the generated `<Table>Cell` has
/// these methods. Bring the trait into scope with
/// `use control_table::RegisterFile;`.
///
/// No method takes a lock. `read`, `write`, `write_split` and
/// `commit_staged` load and store each field of up to 4 bytes whole, with
/// one atomic access of the field's own width, so a reader that interrupts
/// a write sees each such field all old or all new. The writing methods
/// check the bytes before they store anything. See
/// [Reading and writing bytes](crate#reading-and-writing-bytes) for the
/// checks and their order.
pub trait RegisterFile: RegisterMap {
    /// Copies the `dst.len()` bytes of the register map at `addr` into
    /// `dst`.
    ///
    /// Any byte can be read, read-only and skipped ones included. An empty
    /// `dst` reads nothing.
    ///
    /// # Errors
    ///
    /// [`Error::OutOfRange`] when `addr + dst.len()` is past the end of the
    /// map. `dst` is left untouched then.
    fn read(&self, addr: u16, dst: &mut [u8]) -> Result<(), Error> {
        match (addr as usize).checked_add(dst.len()) {
            Some(hi) if hi <= Self::SIZE => {}
            _ => return Err(Error::OutOfRange),
        }
        // SAFETY: the span is inside the map.
        unsafe { read_fields(self.base(), Self::UNIT_START, addr as usize, dst) };
        Ok(())
    }

    /// Returns a raw pointer to the `len` bytes at `addr`, for DMA or a copy
    /// that the caller arranges.
    ///
    /// Reading through it is `unsafe`. The caller reads a field that another
    /// context can store with one load of the field's width or with DMA, and
    /// never turns the span into a slice while a store can happen.
    ///
    /// # Errors
    ///
    /// [`Error::OutOfRange`] when `addr + len` is past the end of the map.
    fn span(&self, addr: u16, len: u16) -> Result<*const [u8], Error> {
        if addr as usize + len as usize > Self::SIZE {
            return Err(Error::OutOfRange);
        }
        let p = self.base().wrapping_add(addr as usize);
        Ok(core::ptr::slice_from_raw_parts(p, len as usize))
    }

    /// Checks `src`, then stores it at `addr`.
    ///
    /// On an error nothing is stored. An empty `src` stores nothing and
    /// returns `Ok`, whatever the address. A span that covers part of a 2 or
    /// 4 byte field loads the field, lays the new bytes over it and stores
    /// it whole.
    ///
    /// # Errors
    ///
    /// - [`Error::OutOfRange`] when the span goes past the end of the map.
    /// - [`Error::AccessError`] when the span touches a byte that is not
    ///   writable.
    /// - [`Error::ValidationError`] when a rule on a field the span covers
    ///   refuses the new value.
    fn write(&self, addr: u16, src: &[u8]) -> Result<(), Error> {
        self.write_split(addr, src, &[])
    }

    /// Like [`write`](RegisterFile::write), with the source in two pieces.
    ///
    /// `head` goes at `addr` and `tail` right after it. Use it when the bytes
    /// come out of a ring buffer and wrap around its end. Pass an empty
    /// `tail` otherwise.
    fn write_split(&self, addr: u16, head: &[u8], tail: &[u8]) -> Result<(), Error> {
        self.check_split(addr, head, tail)?;
        // SAFETY: `check_split` put the span inside the map.
        unsafe { store_fields(self.base(), Self::UNIT_START, addr as usize, head, tail) };
        Ok(())
    }

    /// Runs the checks of [`write_split`](RegisterFile::write_split) without
    /// storing anything.
    ///
    /// The rules see `head` and `tail` in place of the live bytes they would
    /// replace. It pairs with [`store_split`](RegisterFile::store_split) when
    /// the caller needs to act between the check and the store.
    ///
    /// # Errors
    ///
    /// The same as [`write`](RegisterFile::write).
    fn check_split(&self, addr: u16, head: &[u8], tail: &[u8]) -> Result<(), Error> {
        validate(self, addr, head, tail)
    }

    /// Stores `head` then `tail` at `addr` without any check, one store per
    /// naturally aligned unit of 1, 2 or 4 bytes.
    ///
    /// This is the store half of [`write_split`](RegisterFile::write_split),
    /// with the units picked from the address instead of the fields. A span
    /// that goes past the end of the map is dropped and nothing is stored.
    ///
    /// # Safety
    ///
    /// - The caller must pass only bytes that passed
    ///   [`check_split`](RegisterFile::check_split) at this address on this
    ///   table type and have not changed since. Other bytes can put a value
    ///   in a `bool` or enum field that is not one of its values.
    /// - The caller must call it only where no typed access of another width
    ///   can overlap one of its stores. This holds on a single core. A 4-byte
    ///   unit can cover two 2-byte fields, and a 1-byte unit part of a wider
    ///   field.
    unsafe fn store_split(&self, addr: u16, head: &[u8], tail: &[u8]) {
        if addr as usize + head.len() + tail.len() > Self::SIZE {
            return;
        }
        // SAFETY: span bounds-checked above; the caller keeps the contract
        // above.
        unsafe { store_units(self.base().add(addr as usize), head, tail) }
    }

    /// Checks `src` like [`write`](RegisterFile::write), then adds it to
    /// `staged` instead of storing it.
    ///
    /// The check sees the live table with `src` on top. It does not see
    /// writes already in `staged`. Call
    /// [`commit_staged`](RegisterFile::commit_staged) to store them. See
    /// [Staged writes](crate#staged-writes).
    ///
    /// # Errors
    ///
    /// The errors of [`write`](RegisterFile::write), and
    /// [`Error::StagingFull`] when `staged` has no room. On an error nothing
    /// is staged.
    fn stage<const BYTES: usize, const WRITES: usize>(
        &self,
        addr: u16,
        src: &[u8],
        staged: &mut StagedWrites<Self, BYTES, WRITES>,
    ) -> Result<(), Error> {
        self.stage_split(addr, src, &[], staged)
    }

    /// Like [`stage`](RegisterFile::stage), with the source in two pieces.
    ///
    /// `head` and `tail` become one staged write at `addr`.
    fn stage_split<const BYTES: usize, const WRITES: usize>(
        &self,
        addr: u16,
        head: &[u8],
        tail: &[u8],
        staged: &mut StagedWrites<Self, BYTES, WRITES>,
    ) -> Result<(), Error> {
        validate(self, addr, head, tail)?;
        staged.push_split(addr, head, tail)
    }

    /// Stages `head` then `tail` at `addr` without checking them.
    ///
    /// For firmware that has already run
    /// [`check_split`](RegisterFile::check_split) on a frame and decides
    /// afterwards whether to store or to stage it.
    ///
    /// # Errors
    ///
    /// [`Error::StagingFull`] when `staged` has no room. Nothing is staged
    /// then.
    ///
    /// # Safety
    ///
    /// The caller must make sure that `head` and `tail` passed
    /// [`check_split`](RegisterFile::check_split) at `addr` on this table type
    /// and have not changed since.
    unsafe fn stage_split_unchecked<const BYTES: usize, const WRITES: usize>(
        &self,
        addr: u16,
        head: &[u8],
        tail: &[u8],
        staged: &mut StagedWrites<Self, BYTES, WRITES>,
    ) -> Result<(), Error> {
        staged.push_split(addr, head, tail)
    }

    /// Stores every staged write, oldest first, then empties `staged`.
    ///
    /// Where two staged writes cover the same byte, the later one wins. The
    /// bytes are not checked again. Each write is stored like
    /// [`write`](RegisterFile::write) stores, one unit per field.
    fn commit_staged<const BYTES: usize, const WRITES: usize>(
        &self,
        staged: &mut StagedWrites<Self, BYTES, WRITES>,
    ) {
        for (addr, data) in staged.iter() {
            if addr as usize + data.len() <= Self::SIZE {
                // SAFETY: the span is inside the map.
                unsafe { store_fields(self.base(), Self::UNIT_START, addr as usize, data, &[]) };
            }
        }
        staged.clear();
    }
}

impl<M: RegisterMap> RegisterFile for M {}

#[cfg(test)]
mod tests;
