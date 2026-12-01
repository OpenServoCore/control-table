// The unit engine: every load and store of table bytes. A unit is the piece
// of a field that moves in one access. A field of up to 4 bytes is one unit,
// an array is one unit per element, and a wider field is one unit per 4
// bytes.
//
// There are two store paths, and both are needed. `store_fields` follows the
// table's unit map, so each store is one atomic store of a field's own width:
// the safe `write` and `commit_staged` use it. `store_units` picks its units
// from the address alone, which takes fewer instructions, and its stores are
// plain: the `unsafe` `store_split` uses it, under the rule its docs give.

use core::sync::atomic::{AtomicU8, AtomicU16, AtomicU32, Ordering::Relaxed};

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
pub(crate) unsafe fn store_units(dst: *mut u8, head: &[u8], tail: &[u8]) {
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
pub(crate) unsafe fn load_unit(p: *mut u8, w: usize) -> [u8; 4] {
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
pub(crate) unsafe fn store_fields(
    base: *mut u8,
    units: &[u32],
    lo: usize,
    head: &[u8],
    tail: &[u8],
) {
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
pub(crate) unsafe fn read_fields(base: *mut u8, units: &[u32], lo: usize, dst: &mut [u8]) {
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

// Table storage for a test, aligned for every unit width.
#[cfg(test)]
#[repr(align(4))]
pub(crate) struct A4<const N: usize>(pub(crate) [u8; N]);

#[cfg(test)]
mod tests;
