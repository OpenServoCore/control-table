//! `get_elems` and `set_elems` on the cell: a run of array elements copied
//! to or from a slice, one load or store per element, clipped at both ends
//! of the field and of the slice.

use control_table::{Block, RegisterFile, Table};

#[repr(C)]
#[derive(Block)]
pub struct Arrays {
    pub head: u32,
    pub words: [u32; 3],
    pub halves: [u16; 5],
    pub trims: [i16; 5],
    pub bytes: [u8; 7],
    pub tail: u8,
}

mod arrays {
    use super::Arrays;
    use control_table::Section;

    #[repr(C)]
    #[derive(Section)]
    #[ct_section(base = 0, size = 44)]
    pub struct ArraysSec {
        pub arrays: Arrays,
    }
}

#[repr(C)]
#[derive(Table)]
#[ct_table(size = 44)]
pub struct Regs {
    pub arrays: arrays::ArraysSec,
}

use addr::arrays::arrays as a;
use field::arrays::arrays as f;

const SIZE: usize = 44;

/// A cell whose every byte differs from its neighbors, and those bytes.
fn filled() -> (RegsCell, [u8; SIZE]) {
    let bytes: [u8; SIZE] = core::array::from_fn(|i| 0x80 | i as u8);
    let cell = RegsCell::new();
    cell.write(0, &bytes).unwrap();
    (cell, bytes)
}

fn table_bytes(cell: &RegsCell) -> [u8; SIZE] {
    let mut out = [0u8; SIZE];
    cell.read(0, &mut out).unwrap();
    out
}

const FIRSTS: [usize; 8] = [0, 1, 2, 3, 4, 5, 6, usize::MAX];
const LENS: [usize; 6] = [0, 1, 2, 3, 5, 9];

/// For every `first` and slice length: the count, the elements, the slice
/// past the count, and for `set_elems` every table byte outside the span.
macro_rules! check_array {
    ($field:expr, $addr:expr, $ty:ty, $n:expr, $make:expr) => {{
        let make: fn(usize) -> $ty = $make;
        let width = size_of::<$ty>();
        for first in FIRSTS {
            for len in LENS {
                let want = len.min($n - first.min($n));

                let (cell, _) = filled();
                for i in 0..$n {
                    cell.set($field.at(i).unwrap(), make(i));
                }
                let sentinel = make(99);
                let mut dst = [sentinel; 9];
                let got = cell.get_elems($field, first, &mut dst[..len]);
                assert_eq!(got, want, "get_elems count, first {first}, len {len}");
                for (j, v) in dst.iter().enumerate() {
                    let expect = if j < want { make(first + j) } else { sentinel };
                    assert_eq!(*v, expect, "get_elems dst[{j}], first {first}, len {len}");
                }

                let (cell, mut expect) = filled();
                let src: [$ty; 9] = core::array::from_fn(|j| make(50 + j));
                let got = cell.set_elems($field, first, &src[..len]);
                assert_eq!(got, want, "set_elems count, first {first}, len {len}");
                for j in 0..want {
                    let at = $addr as usize + (first + j) * width;
                    expect[at..at + width].copy_from_slice(&src[j].to_ne_bytes());
                }
                assert_eq!(
                    table_bytes(&cell),
                    expect,
                    "set_elems table bytes, first {first}, len {len}"
                );
            }
        }
    }};
}

#[test]
fn u32_elements_copy_in_order_and_clip() {
    check_array!(f::WORDS, a::WORDS, u32, 3, |i| 0x1000_0000
        + i as u32 * 0x0101_0101);
}

#[test]
fn u16_elements_copy_in_order_and_clip() {
    check_array!(f::HALVES, a::HALVES, u16, 5, |i| 0x1000 + i as u16 * 0x0101);
}

#[test]
fn i16_elements_copy_in_order_and_clip() {
    check_array!(f::TRIMS, a::TRIMS, i16, 5, |i| -1000 - i as i16 * 257);
}

#[test]
fn u8_elements_copy_in_order_and_clip() {
    check_array!(f::BYTES, a::BYTES, u8, 7, |i| 0x10 + i as u8);
}

#[test]
fn get_elems_leaves_the_table_as_it_was() {
    let (cell, before) = filled();
    let mut dst = [0u16; 5];
    assert_eq!(cell.get_elems(f::HALVES, 0, &mut dst), 5);
    assert_eq!(table_bytes(&cell), before);
    let at = a::HALVES as usize;
    assert_eq!(dst[0], u16::from_ne_bytes([before[at], before[at + 1]]));
}

#[test]
fn set_then_get_round_trips_a_whole_field() {
    let cell = RegsCell::new();
    let src = [-3i16, 7, i16::MIN, i16::MAX, 0];
    assert_eq!(cell.set_elems(f::TRIMS, 0, &src), 5);
    let mut back = [0i16; 5];
    assert_eq!(cell.get_elems(f::TRIMS, 0, &mut back), 5);
    assert_eq!(back, src);
    for (i, v) in src.iter().enumerate() {
        assert_eq!(cell.get(f::TRIMS.at(i).unwrap()), *v);
    }
}

/// A writer stores whole runs while a reader loads them, all safe code.
/// Each element reads all old or all new. The Miri run is what checks the
/// same code for a data race.
#[test]
fn any_context_reads_each_element_whole() {
    const A: u32 = 0x1111_1111;
    const B: u32 = 0xEEEE_EEEE;
    let cell = RegsCell::new();
    cell.set_elems(f::WORDS, 0, &[A; 3]);
    cell.set_elems(f::HALVES, 0, &[A as u16; 5]);
    let rounds = if cfg!(miri) { 200 } else { 20_000 };
    std::thread::scope(|s| {
        s.spawn(|| {
            for i in 0..rounds {
                let v = if i % 2 == 0 { B } else { A };
                cell.set_elems(f::WORDS, 0, &[v; 3]);
                cell.set_elems(f::HALVES, 0, &[v as u16; 5]);
            }
        });
        s.spawn(|| {
            let (mut words, mut halves) = ([0u32; 3], [0u16; 5]);
            for _ in 0..rounds {
                cell.get_elems(f::WORDS, 0, &mut words);
                cell.get_elems(f::HALVES, 0, &mut halves);
                for v in words {
                    assert!(v == A || v == B, "torn element: {v:#x}");
                }
                for v in halves {
                    assert!(v == A as u16 || v == B as u16, "torn element: {v:#x}");
                }
            }
        });
    });
}
