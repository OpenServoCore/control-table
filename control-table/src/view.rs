use crate::Error;
use crate::field_units::load_atomic;
use crate::units::{copy_at_most_4, read_unit, write_unit};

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
            return Ok(unsafe { load_atomic(self.base.add(lo).cast_mut(), len) });
        }
        if lo >= o_lo && hi <= split {
            // SAFETY: `[lo, hi)` lies inside `[o_lo, split)`, so the offset
            // span is in `o1`.
            return Ok(unsafe { load_le4(self.o1.as_ptr().add(lo - o_lo), len) });
        }
        // SAFETY: as the first load.
        Ok(unsafe { self.read_mixed(lo, len, o_lo) })
    }

    /// A unit the overlay covers in part, or across the seam: the live unit
    /// loaded whole, the overlay's bytes laid over it.
    ///
    /// # Safety
    ///
    /// As [`View::read_fixed`], bounds checked there.
    #[cold]
    unsafe fn read_mixed(&self, lo: usize, len: usize, o_lo: usize) -> [u8; 4] {
        // SAFETY: forwarded.
        let mut out = unsafe { load_atomic(self.base.add(lo).cast_mut(), len) };
        let a = lo.max(o_lo);
        let skip = a - o_lo;
        let (head, tail) = match self.o1.get(skip..) {
            Some(h) => (h, self.o2),
            None => match self.o2.get(skip - self.o1.len()..) {
                Some(t) => (&[][..], t),
                None => return out,
            },
        };
        if let Some(dst) = out.get_mut(a - lo..len) {
            let h = head.len().min(dst.len());
            let (d1, d2) = dst.split_at_mut(h);
            let t = tail.len().min(d2.len());
            if let (Some(s1), Some(s2), Some(d2)) = (head.get(..h), tail.get(..t), d2.get_mut(..t))
            {
                // SAFETY: each source is as long as its destination, at
                // most 4 bytes.
                unsafe {
                    copy_at_most_4(s1.as_ptr(), d1.as_mut_ptr(), d1.len());
                    copy_at_most_4(s2.as_ptr(), d2.as_mut_ptr(), d2.len());
                }
            }
        }
        out
    }
}

/// Load `len` bytes (capped at 4) from `p` into a zero-padded `[u8; 4]`.
///
/// # Safety
/// `p` must be valid for `len.min(4)` byte reads.
unsafe fn load_le4(p: *const u8, len: usize) -> [u8; 4] {
    // SAFETY: caller guarantees `len.min(4)` readable bytes at `p`.
    let v = unsafe { read_unit(p, len) };
    // On little-endian the zero-padded value is already the bytes in memory
    // order. The copy through `out` costs 19 more instructions in
    // `read_fixed` on RV32.
    if cfg!(target_endian = "little") {
        return v.to_le_bytes();
    }
    let mut out = [0u8; 4];
    // SAFETY: `out` holds 4 bytes.
    unsafe { write_unit(out.as_mut_ptr(), v, len) };
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::units::A4;

    #[test]
    fn read_fixed_picks_per_path() {
        // Live 0..12 with the overlay covering 3..9: o1 at 3..6, o2 at 6..9. Each
        // span is one aligned unit, chosen to hit each read_fixed path: fully
        // live (both sides), fully inside o1, inside o2, and every straddle shape.
        let mut live = A4([10u8, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21]);
        let o1 = [0xA0, 0xA1, 0xA2];
        let o2 = [0xB0, 0xB1, 0xB2];
        // SAFETY: `live` outlives the view and nothing else touches it; every
        // span below is aligned for its width.
        unsafe {
            let v = View::new_split(live.0.as_mut_ptr(), 12, 3, &o1, &o2);
            assert_eq!(v.read_fixed(0, 2), Ok([10, 11, 0, 0]));
            assert_eq!(v.read_fixed(10, 2), Ok([20, 21, 0, 0]));
            assert_eq!(v.read_fixed(2, 1), Ok([12, 0, 0, 0]));
            assert_eq!(v.read_fixed(9, 1), Ok([19, 0, 0, 0]));
            assert_eq!(v.read_fixed(4, 2), Ok([0xA1, 0xA2, 0, 0]));
            assert_eq!(v.read_fixed(3, 1), Ok([0xA0, 0, 0, 0]));
            assert_eq!(v.read_fixed(6, 2), Ok([0xB0, 0xB1, 0, 0]));
            // Live low byte, overlay high byte, and the reverse.
            assert_eq!(v.read_fixed(2, 2), Ok([12, 0xA0, 0, 0]));
            assert_eq!(v.read_fixed(8, 2), Ok([0xB2, 19, 0, 0]));
            // Across the seam, and an overlay edge inside a 4-byte unit.
            assert_eq!(v.read_fixed(4, 4), Ok([0xA1, 0xA2, 0xB0, 0xB1]));
            assert_eq!(v.read_fixed(0, 4), Ok([10, 11, 12, 0xA0]));
            assert_eq!(v.read_fixed(8, 4), Ok([0xB2, 19, 20, 21]));
            assert_eq!(v.read_fixed(10, 4), Err(Error::OutOfRange));
            // Empty overlay degenerates to all-live.
            let v = View::new_split(live.0.as_mut_ptr(), 12, 3, &[], &[]);
            assert_eq!(v.read_fixed(4, 4), Ok([14, 15, 16, 17]));
        }
    }
}
