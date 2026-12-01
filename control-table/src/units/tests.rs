use super::*;
use std::vec::Vec;

const LENS: core::ops::RangeInclusive<usize> = 0..=40;

// The copies under Miri: every offset, the lengths that reach every unit
// sequence (a word run of 2 and both ends).
const MIRI_LENS: core::ops::RangeInclusive<usize> = 0..=13;

/// The units of `[0, n)` at `addr` by [`unit_width`], as `(offset, width)`.
fn units(addr: usize, n: usize) -> Vec<(usize, usize)> {
    let mut v = Vec::new();
    let mut i = 0;
    while i < n {
        let w = unit_width(addr + i, n - i);
        v.push((i, w));
        i += w;
    }
    v
}

#[test]
fn unit_width_follows_the_table() {
    // Rows: the address mod 4. Columns: bytes left, 0, 1, 2, 3 and 4 or more.
    const WIDTH: [[usize; 5]; 4] = [[1, 1, 2, 2, 4], [1; 5], [1, 1, 2, 2, 2], [1; 5]];
    for addr in 0..8 {
        for left in LENS {
            assert_eq!(
                unit_width(addr, left),
                WIDTH[addr % 4][left.min(4)],
                "addr {addr} left {left}"
            );
        }
    }
}

/// The units tile the run, each aligned for its width, none across a
/// 4-aligned address, and every aligned field of 2 or 4 bytes inside the run
/// lies in exactly one unit.
#[test]
fn units_keep_every_aligned_field_whole() {
    for addr in 0..8 {
        for n in LENS {
            let u = units(addr, n);
            let mut at = 0;
            for &(i, w) in &u {
                assert_eq!(i, at, "addr {addr} n {n}: the units tile the run");
                assert_eq!((addr + i) % w, 0, "addr {addr} n {n}: unit at {i} of {w}");
                assert_eq!((addr + i) / 4, (addr + i + w - 1) / 4, "addr {addr} n {n}");
                at += w;
            }
            assert_eq!(at, n);
            for fw in [2, 4] {
                for f in (0..n).filter(|f| (addr + f) % fw == 0 && f + fw <= n) {
                    let whole = u.iter().filter(|&&(i, w)| i <= f && f + fw <= i + w);
                    assert_eq!(whole.count(), 1, "addr {addr} n {n}: field of {fw} at {f}");
                }
            }
        }
    }
}

/// The store walker takes the same units as [`unit_width`].
#[test]
fn the_store_walker_takes_the_same_units() {
    let bytes = [0u8; 40];
    for addr in 0..8 {
        for n in LENS {
            let mut got = Vec::new();
            copy_run(addr, &bytes[..n], &mut |i, _, w| got.push((i, w)));
            assert_eq!(got, units(addr, n), "addr {addr} n {n}");
        }
    }
}

#[repr(C, align(4))]
struct Buf([u8; 64]);

fn buf(seed: u8) -> Buf {
    Buf(core::array::from_fn(|i| {
        (i as u8).wrapping_mul(29).wrapping_add(seed)
    }))
}

// Miri refuses a typed access at a misaligned address, so under Miri the
// tests below also check that every unit is aligned on the shared side.

/// A loop over `unit_width` and `load_unit` copies the bytes from every
/// source offset to every destination offset, and changes no byte outside
/// the destination range.
#[test]
fn load_unit_copies_from_every_source_offset() {
    let src = buf(3);
    let clean = buf(0x80);
    let lens = if cfg!(miri) { MIRI_LENS } else { LENS };
    for s in 0..8 {
        for d in 0..4 {
            for n in lens.clone() {
                let mut dst = buf(0x80);
                let at = 8 + d;
                // SAFETY: both ranges are inside their buffers, and nothing
                // else accesses them.
                unsafe {
                    let (dp, sp) = (dst.0.as_mut_ptr().add(at), src.0.as_ptr().add(s));
                    let mut i = 0;
                    while i < n {
                        let w = unit_width(sp.addr() + i, n - i);
                        load_unit(dp.add(i), sp.add(i), w);
                        i += w;
                    }
                }
                let at_n = at + n;
                assert_eq!(dst.0[at..at_n], src.0[s..s + n], "s {s} d {d} n {n}");
                assert_eq!(dst.0[..at], clean.0[..at], "s {s} d {d} n {n}");
                assert_eq!(dst.0[at_n..], clean.0[at_n..], "s {s} d {d} n {n}");
            }
        }
    }
}

/// One unit of each width lands at every destination offset in memory order.
#[test]
fn load_unit_puts_each_width_at_every_offset() {
    let src = buf(11);
    for w in [1, 2, 4] {
        for d in 0..8 {
            let mut dst = buf(0x40);
            // SAFETY: `src + 8` is 4-aligned, both ranges are in bounds.
            unsafe { load_unit(dst.0.as_mut_ptr().add(4 + d), src.0.as_ptr().add(8), w) };
            let mut want = buf(0x40);
            want.0[4 + d..4 + d + w].copy_from_slice(&src.0[8..8 + w]);
            assert_eq!(dst.0, want.0, "w {w} d {d}");
        }
    }
}

/// `store_units` copies a run in one or two parts at every destination and
/// source offset, and changes no byte outside the destination range.
#[test]
fn store_units_copies_every_offset_and_seam() {
    let src = buf(7);
    let clean = buf(0x40);
    let max = if cfg!(miri) { 7 } else { 13 };
    for d in 0..4 {
        for s in 0..4 {
            for hn in 0..=max {
                for tn in 0..=max {
                    let mut dst = buf(0x40);
                    let at = 8 + d;
                    let head = &src.0[s..s + hn];
                    // The tail comes from elsewhere, as after a ring's wrap.
                    let tail = &src.0[40 + s..40 + s + tn];
                    // SAFETY: the range is inside `dst`, apart from `src`.
                    unsafe { store_units(dst.0.as_mut_ptr().add(at), head, tail) };
                    let want = [head, tail].concat();
                    let end = at + hn + tn;
                    assert_eq!(dst.0[at..end], want[..], "d {d} s {s} hn {hn} tn {tn}");
                    assert_eq!(dst.0[..at], clean.0[..at], "d {d} s {s} hn {hn} tn {tn}");
                    assert_eq!(dst.0[end..], clean.0[end..], "d {d} s {s} hn {hn} tn {tn}");
                }
            }
        }
    }
}

/// `seam_split` cuts at the aligned word that holds the seam, and the three
/// pieces, stored one after the other, take the units of the run in one
/// piece.
#[test]
fn seam_split_cuts_at_the_word_that_holds_the_seam() {
    let bytes: [u8; 32] = core::array::from_fn(|i| 0x10 + i as u8);
    for dst in 0..8 {
        for hn in 0..=9 {
            for tn in 0..=9 {
                let (head, tail) = (&bytes[..hn], &bytes[16..16 + tn]);
                let mut word = [0xEE; 4];
                let (pre, n, post) = seam_split(dst, head, tail, &mut word);
                let seam = dst + hn;
                let start = seam & !3;
                let pre_n = start.saturating_sub(dst).min(hn);
                let trail_n = (start + 4 - seam).min(tn);
                let whole = [head, tail].concat();
                let at = std::format!("dst {dst} hn {hn} tn {tn}");
                assert_eq!(pre, &head[..pre_n], "{at}");
                assert_eq!(post, &tail[trail_n..], "{at}");
                assert_eq!(word[..n], whole[pre_n..hn + trail_n], "{at}");
                assert!(word[n..].iter().all(|&b| b == 0xEE), "{at}");
                let mut got = Vec::new();
                let mut off = 0;
                for piece in [pre, &word[..n], post] {
                    copy_run(dst + off, piece, &mut |i, _, w| got.push((off + i, w)));
                    off += piece.len();
                }
                assert_eq!(got, units(dst, hn + tn), "{at}");
            }
        }
    }
}

/// Every naturally aligned 2- and 4-byte field inside a commit lands in
/// exactly one store, wherever the commit starts, ends or splits at the
/// ring seam; each store is aligned for its width, in address order, and
/// the stores reassemble the source bytes.
#[test]
fn copy_stores_each_aligned_field_whole() {
    let src: [u8; 16] = core::array::from_fn(|i| 0xA0 | i as u8);
    for dst in 0..8usize {
        for len in 0..=src.len() {
            for split in 0..=len {
                let (head, tail) = src[..len].split_at(split);
                let mut stores = [(0usize, [0u8; 4], 0usize); 16];
                let mut n = 0;
                let mut record = |i, u, w| {
                    stores[n] = (i, u, w);
                    n += 1;
                };
                // The unit stream store_units writes: one run, or the seam's three.
                if tail.is_empty() {
                    copy_run(dst, head, &mut record);
                } else {
                    let mut word = [0u8; 4];
                    let (pre, n, post) = seam_split(dst, head, tail, &mut word);
                    let runs = [(0, pre), (pre.len(), &word[..n]), (pre.len() + n, post)];
                    for (at, src) in runs {
                        copy_run(dst + at, src, &mut |i, u, w| record(at + i, u, w));
                    }
                }
                let stores = &stores[..n];
                assert!(
                    stores.iter().all(|&(i, _, w)| (dst + i) % w == 0)
                        && stores.windows(2).all(|p| p[0].0 + p[0].2 == p[1].0),
                    "unaligned or out-of-order store: dst {dst} len {len} split {split}"
                );
                let mut out = [0u8; 16];
                for &(i, u, w) in stores {
                    out[i..i + w].copy_from_slice(&u[..w]);
                }
                assert_eq!(out[..len], src[..len], "dst {dst} len {len} split {split}");
                for w in [2usize, 4] {
                    for f in (dst..dst + len).filter(|a| a % w == 0 && a + w <= dst + len) {
                        let whole = stores
                            .iter()
                            .filter(|&&(i, _, sw)| dst + i <= f && f + w <= dst + i + sw)
                            .count();
                        assert_eq!(
                            whole, 1,
                            "field {f}+{w} at dst {dst} len {len} split {split}"
                        );
                    }
                }
            }
        }
    }
}
