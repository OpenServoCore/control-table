//! Copies that move each naturally aligned unit of memory with one access.
//!
//! A unit is the largest naturally aligned piece at an address. It is 1 byte
//! at an odd address, 2 bytes at an address that is 2 mod 4, and 4 bytes at an
//! address that is 0 mod 4. Near the end of a copy it is narrower when fewer
//! bytes are left: 1 byte when 1 byte is left, 2 bytes when 2 or 3 are left.
//! [`unit_width`] gives the width. The units of a copy follow each other in
//! ascending address order, and no unit crosses a 4-aligned address.
//!
//! A copy has two sides. The shared side is memory that an interrupt handler
//! on the same core can load or store while the copy runs, like a live table.
//! The private side is memory that nothing else accesses during the copy,
//! like a frame buffer. The units come from the shared side's address alone.
//! The shared side sees exactly one volatile access per unit, of the unit's
//! width. The accesses to the private side are plain, and their widths are
//! not part of the contract, so the private side can be at any address.
//!
//! [`load_unit`] is the load side for one unit. A copy out of a table is a
//! loop over [`unit_width`] and [`load_unit`], which leaves the caller free
//! to skip a part that DMA copies. [`RegisterFile::store_split`] is the store
//! side, with the same units.
//!
//! # What one access per unit guarantees
//!
//! A naturally aligned field of 1, 2 or 4 bytes that lies wholly inside the
//! copy is covered by exactly one unit. An interrupt is taken between two
//! instructions. Therefore a copy that an interrupt handler preempts reads
//! such a field all old or all new, and a handler that preempts a store
//! sees such a field all old or all new.
//!
//! # What it does not guarantee
//!
//! - Two fields can come from different moments.
//! - A field wider than 4 bytes is several units.
//! - A field that is not naturally aligned, or that the copy covers only in
//!   part, can be torn.
//! - A 4-byte unit can cover two 2-byte fields, and a 1-byte unit can be part
//!   of a wider field. An access of another width that overlaps a unit is not
//!   ordered against it.
//! - Nothing holds against a second core, or against a writer that stores a
//!   field in pieces, like a DMA channel with byte beats.
//!
//! Rust's memory model does not describe this case, so it is a rule about the
//! machine. The safe byte methods of [`RegisterFile`] use an atomic access of
//! each field's own width instead and need none of it.
//!
//! # Example
//!
//! A copy of `n` bytes out of shared memory, as a reply that reads a table
//! does it:
//!
//! ```
//! use control_table::units::{load_unit, unit_width};
//!
//! /// Copies `n` bytes from shared memory at `src` to `dst`.
//! ///
//! /// # Safety
//! ///
//! /// As `load_unit`, for each unit of the `n` bytes.
//! unsafe fn load_units(dst: *mut u8, src: *const u8, n: usize) {
//!     let mut i = 0;
//!     while i < n {
//!         let w = unit_width(src.addr() + i, n - i);
//!         // SAFETY: `unit_width` keeps the unit inside the `n` bytes and
//!         // aligned for `w` at `src`.
//!         unsafe { load_unit(dst.add(i), src.add(i), w) };
//!         i += w;
//!     }
//! }
//!
//! #[repr(C, align(4))]
//! struct Words([u8; 8]);
//!
//! let shared = Words([1, 2, 3, 4, 5, 6, 7, 8]);
//! let mut out = [0u8; 6];
//! // SAFETY: `shared` and `out` are valid for the copy and nothing else
//! // accesses them.
//! unsafe { load_units(out.as_mut_ptr(), shared.0.as_ptr().add(1), 6) };
//! assert_eq!(out, [2, 3, 4, 5, 6, 7]);
//! ```
//!
//! [`RegisterFile`]: crate::RegisterFile
//! [`RegisterFile::store_split`]: crate::RegisterFile::store_split

/// Returns the width in bytes, 1, 2 or 4, of the unit at address `addr` with
/// `left` bytes of the copy to go.
///
/// The width is 1 when `addr` is odd or `left` is below 2, else 2 when
/// `addr` is 2 mod 4 or `left` is below 4, else 4. The unit is aligned for
/// its width at `addr`, and it never ends past `left` bytes when `left` is
/// at least 1.
#[inline(always)]
pub const fn unit_width(addr: usize, left: usize) -> usize {
    if addr & 1 != 0 || left < 2 {
        1
    } else if addr & 2 != 0 || left < 4 {
        2
    } else {
        4
    }
}

/// Copies one unit of `w` bytes from shared memory at `src` to private memory
/// at `dst`.
///
/// The load is one volatile load of `w` bytes at `src`. The store is one
/// store of `w` bytes when `dst` is aligned for it, and `w` byte stores in
/// address order otherwise. The bytes keep their order in memory.
///
/// # Safety
///
/// The caller guarantees all of the following.
///
/// - `w` is 1, 2 or 4.
/// - `src` is aligned for `w` and valid for a volatile read of `w` bytes.
/// - `dst` is valid for writes of `w` bytes, and nothing else accesses those
///   bytes during the call. They do not overlap the bytes at `src`.
/// - Every other party that accesses the bytes at `src` during the call is
///   an interrupt handler on the same core that accesses each field with one
///   aligned access. See the [module docs](self) for what the load then
///   guarantees.
#[inline(always)]
pub unsafe fn load_unit(dst: *mut u8, src: *const u8, w: usize) {
    // SAFETY: the caller's contract above.
    unsafe {
        let v = match w {
            4 => src.cast::<u32>().read_volatile(),
            2 => src.cast::<u16>().read_volatile() as u32,
            _ => src.read_volatile() as u32,
        };
        if dst.addr() & (w - 1) == 0 {
            match w {
                4 => dst.cast::<u32>().write(v),
                2 => dst.cast::<u16>().write(v as u16),
                _ => dst.write(v as u8),
            }
        } else {
            write_unit(dst, v, w);
        }
    }
}

/// Stores the low `min(width, 4)` bytes of `v` at `dst` in native byte order,
/// one byte store each: the bytes of `v` as a `width`-byte integer, the way
/// a store of that width would lay them out. `dst` needs no alignment.
///
/// # Safety
/// `dst` is valid for writes of `min(width, 4)` bytes.
#[inline(always)]
pub(crate) unsafe fn write_unit(dst: *mut u8, v: u32, width: usize) {
    // A chain of byte stores from a register: a copy of the bytes would be
    // a run-time-length `memcpy` call.
    // SAFETY (each store): its offset is below `min(width, 4)`.
    #[cfg(target_endian = "little")]
    unsafe {
        if width == 0 {
            return;
        }
        dst.write(v as u8);
        if width == 1 {
            return;
        }
        dst.add(1).write((v >> 8) as u8);
        if width == 2 {
            return;
        }
        dst.add(2).write((v >> 16) as u8);
        if width == 3 {
            return;
        }
        dst.add(3).write((v >> 24) as u8);
    }
    #[cfg(target_endian = "big")]
    unsafe {
        match width {
            0 => {}
            1 => dst.write(v as u8),
            2 => {
                dst.write((v >> 8) as u8);
                dst.add(1).write(v as u8);
            }
            3 => {
                dst.write((v >> 16) as u8);
                dst.add(1).write((v >> 8) as u8);
                dst.add(2).write(v as u8);
            }
            _ => {
                dst.write((v >> 24) as u8);
                dst.add(1).write((v >> 16) as u8);
                dst.add(2).write((v >> 8) as u8);
                dst.add(3).write(v as u8);
            }
        }
    }
}

/// Copies `n` bytes from `src` to `dst`. A count of 0 to 3 is copied in
/// place, one byte load and store each in address order, and makes no call.
/// A larger count goes to `core::ptr::copy_nonoverlapping`, which calls
/// `memcpy`.
///
/// # Safety
/// `src` is valid for reads and `dst` for writes of `n` bytes, and the two
/// do not overlap.
#[inline(always)]
pub(crate) unsafe fn copy_bytes(src: *const u8, dst: *mut u8, n: usize) {
    // SAFETY (each access): its offset is below `n`.
    unsafe {
        if n <= 3 {
            // Volatile, so each byte stays one load and one store and the
            // compiler cannot join them into a `memcpy` call.
            if n == 0 {
                return;
            }
            dst.write_volatile(src.read_volatile());
            if n == 1 {
                return;
            }
            dst.add(1).write_volatile(src.add(1).read_volatile());
            if n == 2 {
                return;
            }
            dst.add(2).write_volatile(src.add(2).read_volatile());
        } else {
            core::ptr::copy_nonoverlapping(src, dst, n);
        }
    }
}

/// Copies `min(n, 4)` bytes from `src` to `dst`, one byte load and store
/// each in address order, with no loop and no call.
///
/// # Safety
/// `src` is valid for reads and `dst` for writes of `min(n, 4)` bytes, and
/// the two do not overlap.
#[inline(always)]
pub(crate) unsafe fn copy_at_most_4(src: *const u8, dst: *mut u8, n: usize) {
    // SAFETY (each access): its offset is below `min(n, 4)`.
    unsafe {
        if n == 0 {
            return;
        }
        dst.write_volatile(src.read_volatile());
        if n == 1 {
            return;
        }
        dst.add(1).write_volatile(src.add(1).read_volatile());
        if n == 2 {
            return;
        }
        dst.add(2).write_volatile(src.add(2).read_volatile());
        if n == 3 {
            return;
        }
        dst.add(3).write_volatile(src.add(3).read_volatile());
    }
}

/// Loads `min(width, 4)` bytes at `src` as an integer of that width in
/// native byte order, one byte load each. The bytes above it are zero. `src`
/// needs no alignment.
///
/// # Safety
/// `src` is valid for reads of `min(width, 4)` bytes.
#[inline(always)]
pub(crate) unsafe fn read_unit(src: *const u8, width: usize) -> u32 {
    // SAFETY (each load): its offset is below `min(width, 4)`.
    unsafe {
        if width == 0 {
            return 0;
        }
        let mut v = src.read() as u32;
        if width == 1 {
            return v;
        }
        #[cfg(target_endian = "little")]
        {
            v |= (src.add(1).read() as u32) << 8;
            if width == 2 {
                return v;
            }
            v |= (src.add(2).read() as u32) << 16;
            if width == 3 {
                return v;
            }
            v | (src.add(3).read() as u32) << 24
        }
        #[cfg(target_endian = "big")]
        {
            v = v << 8 | src.add(1).read() as u32;
            if width == 2 {
                return v;
            }
            v = v << 8 | src.add(2).read() as u32;
            if width == 3 {
                return v;
            }
            v << 8 | src.add(3).read() as u32
        }
    }
}

// The store side, which `RegisterFile::store_split` uses.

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
pub(crate) fn seam_split<'a>(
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
    // `lead` holds at most `off` bytes and `trail` at most `4 - off`.
    let h = lead.len();
    let n = h + trail.len();
    let Some((a, b)) = word.get_mut(..n).and_then(|w| w.split_at_mut_checked(h)) else {
        return (pre, 0, post);
    };
    // SAFETY: `a` holds `lead.len()` bytes and `b` `trail.len()`, each at
    // most 4.
    unsafe {
        copy_at_most_4(lead.as_ptr(), a.as_mut_ptr(), a.len());
        copy_at_most_4(trail.as_ptr(), b.as_mut_ptr(), b.len());
    }
    (pre, n, post)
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

// Table storage for a test, aligned for every unit width.
#[cfg(test)]
#[repr(align(4))]
pub(crate) struct A4<const N: usize>(pub(crate) [u8; N]);

#[cfg(test)]
mod tests;
