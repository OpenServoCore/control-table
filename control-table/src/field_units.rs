// The field-unit engine: every load and store of table bytes that the safe
// methods make. A unit is the piece of a field that moves in one access. A
// field of up to 4 bytes is one unit, an array is one unit per element, and a
// wider field is one unit per 4 bytes. The units come from the table's unit
// map, and each access is one atomic load or store of the unit's width.
//
// The `unsafe` `store_split` takes its units from the address instead, with
// the store side of `units`, which takes fewer instructions.

use crate::units::{read_unit, seam_split, write_unit};
use core::sync::atomic::{AtomicU8, AtomicU16, AtomicU32, Ordering::Relaxed};

/// The width of one unit of a field of type `T`: its alignment, capped at
/// 4. A field of up to 4 bytes is one unit, an array one per element, a
/// wider field one per 4 bytes. Used by the derives for `UNIT_START`.
pub const fn field_unit_width<T>() -> usize {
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
    let w = field_unit_width::<T>();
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
    let w = field_unit_width::<T>();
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

/// Loads elements `first..` of the `n`-element array at `p` into `dst`, one
/// [`load_field`] per element in address order. Returns the count loaded:
/// `dst.len()` capped at `n - first`, 0 when `first >= n`.
///
/// # Safety
///
/// `p` points to an `[R; n]` inside a table, from the cell's `UnsafeCell`,
/// and aligned for `R`.
#[inline(always)]
pub unsafe fn load_elems<T: From<R>, R: crate::Scalar>(
    p: *mut R,
    n: usize,
    first: usize,
    dst: &mut [T],
) -> usize {
    let Some(left) = n.checked_sub(first) else {
        return 0;
    };
    // `black_box` hides a count the caller makes constant. Folded, the loop
    // unrolls to a load and a store per element, 64 instructions for 32
    // `i16` on RV32 against about 20 with the loop kept.
    let count = core::hint::black_box(left).min(dst.len());
    let dst = dst.get_mut(..count).unwrap_or_default();
    // SAFETY: `first <= n`, so `src` stays inside the array or one past it.
    let mut src = unsafe { p.add(first) };
    for d in dst {
        // SAFETY: `count <= n - first`, so every load is an element of the
        // array, as `load_field` needs.
        unsafe {
            *d = T::from(load_field(src));
            src = src.add(1);
        }
    }
    count
}

/// Stores `src` into elements `first..` of the `n`-element array at `p`, one
/// [`store_field`] per element in address order. Returns the count stored,
/// capped as [`load_elems`].
///
/// # Safety
///
/// As [`load_elems`].
#[inline(always)]
pub unsafe fn store_elems<T: Copy, R: crate::Scalar + From<T>>(
    p: *mut R,
    n: usize,
    first: usize,
    src: &[T],
) -> usize {
    let Some(left) = n.checked_sub(first) else {
        return 0;
    };
    // `black_box`: as in `load_elems`.
    let count = core::hint::black_box(left).min(src.len());
    let src = src.get(..count).unwrap_or_default();
    // SAFETY: as in `load_elems`.
    let mut dst = unsafe { p.add(first) };
    for &v in src {
        // SAFETY: as in `load_elems`.
        unsafe {
            store_field(dst, R::from(v));
            dst = dst.add(1);
        }
    }
    count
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
pub(crate) unsafe fn load_atomic(p: *mut u8, w: usize) -> [u8; 4] {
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
/// As [`load_atomic`].
#[inline(always)]
unsafe fn store_atomic(p: *mut u8, w: usize, v: [u8; 4]) {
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
/// As [`load_atomic`].
#[cold]
#[inline(never)]
unsafe fn merge_unit(p: *mut u8, w: usize, skip: usize, n: usize, src: &[u8]) -> &[u8] {
    // SAFETY: forwarded.
    let mut v = unsafe { load_atomic(p, w) };
    let src_n = src.get(..n).unwrap_or(src);
    let dst = v.get_mut(skip..).unwrap_or(&mut []);
    let k = dst.len().min(src_n.len());
    if let (Some(d), Some(s)) = (dst.get_mut(..k), src_n.get(..k)) {
        d.copy_from_slice(s);
    }
    let rest = src.get(k..).unwrap_or(&[]);
    // SAFETY: forwarded.
    unsafe { store_atomic(p, w, v) };
    rest
}

/// Stores `src` at table address `lo`, one atomic store per unit of the
/// field it lands in.
///
/// # Safety
/// `lo + src.len() <= SIZE` of the map `base` and `units` come from.
#[inline(never)]
unsafe fn store_run(base: *mut u8, units: &[u32], lo: usize, src: &[u8]) {
    let mut rest = src;
    plan_run(units, lo, src.len(), |u, w, skip, n| {
        // SAFETY: the unit holds a byte of the span, inside the map, and is
        // aligned for its width (`RegisterMap::UNIT_START`).
        let p = unsafe { base.add(u) };
        // SAFETY: as above.
        unsafe {
            match rest.split_at_checked(w) {
                Some((now, r)) if n == w => {
                    let mut v = [0u8; 4];
                    // `now` holds `w` bytes, at most 4: a byte copy through a
                    // register, where `copy_from_slice` calls `memcpy`.
                    write_unit(v.as_mut_ptr(), read_unit(now.as_ptr(), w), w);
                    store_atomic(p, w, v);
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
pub(crate) unsafe fn read_fields(base: *mut u8, units: &[u32], lo: usize, dst: &mut [u8]) {
    let len = dst.len();
    let mut rest = dst;
    plan_run(units, lo, len, |u, w, skip, n| {
        // SAFETY: as in `store_run`.
        let v = unsafe { load_atomic(base.add(u), w) };
        rest = copy_part(v, skip, n, core::mem::take(&mut rest));
    });
}

/// The `n` bytes of a loaded unit from byte `skip` into `dst`; returns the
/// rest of `dst`.
#[inline(always)]
fn copy_part(v: [u8; 4], skip: usize, n: usize, dst: &mut [u8]) -> &mut [u8] {
    let (now, rest) = match dst.split_at_mut_checked(n.min(dst.len())) {
        Some(parts) => parts,
        None => (&mut [][..], &mut [][..]),
    };
    // On little-endian a shift picks the bytes from `skip`. The loads out of
    // `v` below take a stack round trip and 12 more instructions in
    // `read_fields` on RV32.
    if cfg!(target_endian = "little") {
        // `skip <= 3`: the shift stays under 32.
        // SAFETY: `now` holds `now.len()` bytes.
        unsafe {
            write_unit(
                now.as_mut_ptr(),
                u32::from_le_bytes(v) >> (8 * skip),
                now.len(),
            )
        };
    } else {
        let m = now.len().min(4usize.saturating_sub(skip));
        // SAFETY: `skip + m <= 4`, so the loads stay in `v`, and `now` holds
        // at least `m` bytes.
        unsafe {
            write_unit(
                now.as_mut_ptr(),
                read_unit(v.as_ptr().wrapping_add(skip), m),
                m,
            )
        };
    }
    rest
}

#[cfg(test)]
mod tests;
