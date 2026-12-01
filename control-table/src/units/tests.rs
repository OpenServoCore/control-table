use super::*;
use crate::Error;
use crate::map::{RegisterFile, RegisterMap, SectionMeta};
use crate::stage::StagedWrites;
use core::cell::UnsafeCell;
use std::vec::Vec;

fn read_n<M: RegisterMap, const N: usize>(m: &M, addr: u16) -> Result<[u8; N], Error> {
    let mut out = [0u8; N];
    m.read(addr, &mut out).map(|()| out)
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

// --- Field-unit fixture: 16 bytes as [u8 u8 u16] [u32] [u16 u8 u8] [u16 u16],
// no rules. The bits past byte 15 are set, as the derive sets them. ---

const UNITS_SIZE: usize = 16;
const UNITS_START: &[u32] = &[0xFFFF_5D17];
const UNITS: &[(usize, usize)] = &[
    (0, 1),
    (1, 1),
    (2, 2),
    (4, 4),
    (8, 2),
    (10, 1),
    (11, 1),
    (12, 2),
    (14, 2),
];

struct UnitFix {
    store: UnsafeCell<[u32; UNITS_SIZE / 4]>,
}

// SAFETY: every access is atomic.
unsafe impl Sync for UnitFix {}

impl UnitFix {
    fn new(init: [u8; UNITS_SIZE]) -> Self {
        let mut words = [0u32; UNITS_SIZE / 4];
        for (w, c) in words.iter_mut().zip(init.chunks(4)) {
            *w = u32::from_ne_bytes([c[0], c[1], c[2], c[3]]);
        }
        Self {
            store: UnsafeCell::new(words),
        }
    }
}

// SAFETY: `base` is the 4-aligned `SIZE`-byte store, `UNIT_START` lists its
// units.
unsafe impl RegisterMap for UnitFix {
    const SIZE: usize = UNITS_SIZE;
    const WRITABLE: &'static [u32] = &[!0];
    const SECTIONS: &'static [SectionMeta] = &[];
    const UNIT_START: &'static [u32] = UNITS_START;
    fn base(&self) -> *mut u8 {
        self.store.get().cast()
    }
}

/// The walk names each unit of the map the span touches once, in order, at
/// its own start and width, with the covered bytes tiling the span.
#[test]
fn unit_walk_follows_the_unit_map() {
    for lo in 0..UNITS_SIZE {
        for len in 0..=UNITS_SIZE - lo {
            let mut seen = Vec::<(usize, usize, usize, usize)>::new();
            plan_run(UNITS_START, lo, len, |u, w, skip, n| {
                seen.push((u, w, skip, n));
            });
            let want = UNITS
                .iter()
                .filter(|&&(u, w)| len > 0 && u < lo + len && lo < u + w);
            assert!(
                seen.iter().map(|&(u, w, _, _)| (u, w)).eq(want.copied()),
                "units of [{lo}, {})",
                lo + len
            );
            let mut at = lo;
            for &(u, _, skip, n) in &seen {
                assert_eq!(u + skip, at, "span [{lo}, {})", lo + len);
                at += n;
            }
            assert_eq!(at, lo + len);
        }
    }
}

/// A unit map with no words is one unit per byte.
#[test]
fn unit_walk_without_a_map_moves_bytes() {
    let mut seen = Vec::<(usize, usize)>::new();
    plan_run(&[], 3, 5, |u, w, _, _| seen.push((u, w)));
    assert_eq!(seen, [(3, 1), (4, 1), (5, 1), (6, 1), (7, 1)]);
}

/// The field-unit store and copy-out read move the same bytes as a plain
/// copy, wherever the span starts, ends or splits at the seam, and keep the
/// other bytes of a field the span covers in part.
#[test]
fn field_unit_store_and_read_match_a_byte_copy() {
    let init: [u8; UNITS_SIZE] = core::array::from_fn(|i| 0xE0 | i as u8);
    let src: [u8; UNITS_SIZE] = core::array::from_fn(|i| 0x10 + i as u8);
    for lo in 0..UNITS_SIZE {
        for len in 0..=UNITS_SIZE - lo {
            for split in 0..=len {
                let m = UnitFix::new(init);
                let (head, tail) = src[..len].split_at(split);
                m.write_split(lo as u16, head, tail).unwrap();
                let mut want = init;
                want[lo..lo + len].copy_from_slice(&src[..len]);
                let got: [u8; UNITS_SIZE] = read_n(&m, 0).unwrap();
                assert_eq!(got, want, "lo {lo} len {len} split {split}");
                let mut part = [0u8; UNITS_SIZE];
                m.read(lo as u16, &mut part[..len]).unwrap();
                assert_eq!(part[..len], want[lo..lo + len], "read lo {lo} len {len}");
            }
        }
    }
}

#[test]
fn commit_stores_by_field_units() {
    let m = UnitFix::new([0; UNITS_SIZE]);
    let mut staged = StagedWrites::<UnitFix>::new();
    m.stage(5, &[0xAA, 0xBB], &mut staged).unwrap();
    m.stage(1, &[1, 2, 3], &mut staged).unwrap();
    m.commit_staged(&mut staged);
    assert!(staged.is_empty());
    assert_eq!(read_n::<_, 8>(&m, 0), Ok([0, 1, 2, 3, 0, 0xAA, 0xBB, 0]));
}

#[test]
fn span_is_bounds_checked() {
    let m = UnitFix::new([0; UNITS_SIZE]);
    let s = m.span(4, 4).unwrap();
    assert_eq!(s.len(), 4);
    assert_eq!(s.cast::<u8>(), m.base().wrapping_add(4).cast_const());
    assert!(m.span(16, 0).is_ok());
    assert_eq!(m.span(13, 4), Err(Error::OutOfRange));
}
