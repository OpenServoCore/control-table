//! The two ways to hold a table. The plain table is the struct with ordinary
//! borrows. The cell takes `&self` in every call, copies values in and out,
//! and hands out no reference into the table.

#![allow(unused)]

use control_table::{Error, Field, RegisterFile, RegisterMap, StagedWrites, ValidationKind};

include!("ui_safe/support/table.rs");

use addr::config::limits as a;
use field::config::limits as f;

#[test]
fn plain_table_uses_ordinary_borrows() {
    let mut t = Regs::new();
    t.config.limits.max_ratio = 7;
    t.config.limits.mode = Mode::Run;
    assert_eq!(&t.as_bytes()[2..4], &[7, 1]);

    // The byte interface over an exclusive borrow, same checks as the cell.
    t.share().write(a::MAX_RATIO, &[80]).unwrap();
    assert_eq!(
        t.share().write(a::MAX_RATIO, &[200]),
        Err(Error::Validation(ValidationKind::Compare))
    );
    assert_eq!(t.config.limits.max_ratio, 80);
}

#[test]
fn cell_wraps_and_returns_the_table() {
    let mut t = Regs::new();
    t.config.limits.count = 9;
    let mut cell = RegsCell::from_table(t);
    assert_eq!(cell.get(f::COUNT), 9);
    cell.get_mut().config.limits.count = 10;
    assert_eq!(cell.into_inner().config.limits.count, 10);
}

#[test]
fn get_and_set_copy_every_scalar_kind() {
    let cell = RegsCell::new();
    cell.set(f::MODEL, 0x0102u16);
    cell.set(f::MAX_RATIO, 42u8);
    cell.set(f::MODE, Mode::Run);
    cell.set(f::ENABLED, true);
    cell.set(f::TRIM, -3i16);
    cell.set(f::COUNT, 0xDEAD_BEEFu32);
    cell.set(f::LEVEL, 1.5f32);
    assert_eq!(cell.get(f::MODEL), 0x0102);
    assert_eq!(cell.get(f::MAX_RATIO), 42);
    assert_eq!(cell.get(f::MODE), Mode::Run);
    assert!(cell.get(f::ENABLED));
    assert_eq!(cell.get(f::TRIM), -3);
    assert_eq!(cell.get(f::COUNT), 0xDEAD_BEEF);
    assert_eq!(cell.get(f::LEVEL), 1.5);
}

#[test]
fn typed_set_skips_the_host_rules() {
    // Firmware owns the table: read-only and compare rules are for the host.
    let cell = RegsCell::new();
    cell.set(f::MODEL, 7);
    cell.set(f::MAX_RATIO, 200);
    assert_eq!(cell.write(a::MODEL, &[1, 0]), Err(Error::Access));
    assert_eq!((cell.get(f::MODEL), cell.get(f::MAX_RATIO)), (7, 200));
}

#[test]
fn a_token_carries_the_field_address() {
    assert_eq!(f::MAX_RATIO.addr(), a::MAX_RATIO);
    assert_eq!(f::POINTS.addr(), a::POINTS);
    let third: Field<config::Config, u16> = f::POINTS.at(2).unwrap();
    assert_eq!(third.addr(), a::POINTS + 4);
    assert!(f::POINTS.at(4).is_none());
}

#[test]
fn array_elements_load_and_store_by_index() {
    let cell = RegsCell::new();
    for (i, point) in f::POINTS.elems().enumerate() {
        cell.set(point, 100 + i as u16);
    }
    assert_eq!(f::POINTS.elems().count(), 4);
    assert_eq!(cell.get(f::POINTS.at(3).unwrap()), 103);
    let mut bytes = [0u8; 8];
    cell.read(a::POINTS, &mut bytes).unwrap();
    assert_eq!(bytes, [100, 0, 101, 0, 102, 0, 103, 0]);
}

#[test]
fn read_copies_into_the_caller_buffer() {
    let cell = RegsCell::new();
    cell.set(f::COUNT, 0x0403_0201);
    let mut four = [0u8; 4];
    cell.read(a::COUNT, &mut four).unwrap();
    assert_eq!(four, [1, 2, 3, 4]);

    // A span that starts and ends inside fields reads the same bytes.
    let mut mid = [0u8; 2];
    cell.read(a::COUNT + 1, &mut mid).unwrap();
    assert_eq!(mid, [2, 3]);

    let mut past = [0u8; 2];
    assert_eq!(cell.read(23, &mut past), Err(Error::OutOfRange));
    assert_eq!(cell.read(24, &mut []), Ok(()));
    assert_eq!(cell.read(25, &mut []), Err(Error::OutOfRange));
}

#[test]
fn span_is_a_bounds_checked_raw_pointer() {
    let cell = RegsCell::new();
    let s: *const [u8] = cell.span(a::COUNT, 4).unwrap();
    assert_eq!(s.len(), 4);
    assert_eq!(
        s.cast::<u8>() as usize,
        cell.as_ptr() as usize + a::COUNT as usize
    );
    assert_eq!(cell.span(22, 3).err(), Some(Error::OutOfRange));
}

#[test]
fn check_values_runs_only_the_bool_and_enum_rules() {
    // The whole table as an image. `model` is read-only and `max_ratio` is
    // past its bound: neither matters here.
    let mut image = [0u8; 24];
    image[..2].copy_from_slice(&[0x34, 0x12]);
    image[a::MAX_RATIO as usize] = 250;
    image[a::MODE as usize] = 1;
    image[a::ENABLED as usize] = 1;
    assert_eq!(RegsCell::check_values(0, &image), Ok(()));

    let bad = Err(Error::Validation(ValidationKind::Enum));
    image[a::MODE as usize] = 2;
    assert_eq!(RegsCell::check_values(0, &image), bad);
    // A part of the image, by its address.
    assert_eq!(RegsCell::check_values(a::MODE, &[2]), bad);
    assert_eq!(RegsCell::check_values(a::MODE, &[1, 3]), bad);
    assert_eq!(RegsCell::check_values(a::MODE, &[1, 1, 0xFF]), Ok(()));
    assert_eq!(RegsCell::check_values(a::MODE + 1, &[1]), Ok(()));

    assert_eq!(RegsCell::check_values(24, &[]), Ok(()));
    assert_eq!(RegsCell::check_values(20, &[0; 5]), Err(Error::OutOfRange));
    assert_eq!(
        RegsCell::check_values(u16::MAX, &[0; 2]),
        Err(Error::OutOfRange)
    );
}

#[test]
fn set_bytes_stores_what_the_host_may_not_and_keeps_bool_and_enum_valid() {
    let cell = RegsCell::new();
    // A read-only field and a value past its compare bound.
    cell.set_bytes(a::MODEL, &[0x34, 0x12, 250]).unwrap();
    assert_eq!((cell.get(f::MODEL), cell.get(f::MAX_RATIO)), (0x1234, 250));

    let bad = Err(Error::Validation(ValidationKind::Enum));
    assert_eq!(cell.set_bytes(a::MAX_RATIO, &[9, 1, 2]), bad);
    assert_eq!(cell.get(f::MAX_RATIO), 250, "nothing is stored on an error");
    cell.set_bytes(a::MAX_RATIO, &[9, 1, 1]).unwrap();
    assert_eq!(
        (
            cell.get(f::MAX_RATIO),
            cell.get(f::MODE),
            cell.get(f::ENABLED)
        ),
        (9, Mode::Run, true)
    );

    // A span inside a field keeps the field's other bytes.
    cell.set(f::COUNT, 0x1122_3344);
    cell.set_bytes(a::COUNT + 1, &[0xAA]).unwrap();
    assert_eq!(cell.get(f::COUNT), 0x1122_AA44);
    assert_eq!(cell.set_bytes(23, &[0, 0]), Err(Error::OutOfRange));
}

#[test]
fn a_host_write_cannot_plant_an_invalid_bool_or_enum() {
    let cell = RegsCell::new();
    let bad = Err(Error::Validation(ValidationKind::Enum));
    assert_eq!(cell.write(a::MODE, &[2]), bad);
    assert_eq!(cell.write(a::ENABLED, &[2]), bad);
    // One span over both, the bad byte last: nothing is stored.
    assert_eq!(cell.write(a::MAX_RATIO, &[9, 1, 7]), bad);
    assert_eq!(cell.get(f::MAX_RATIO), 0);
    assert_eq!(cell.get(f::MODE), Mode::Idle);
    assert!(!cell.get(f::ENABLED));
}

#[test]
fn a_write_inside_a_field_keeps_its_other_bytes() {
    let cell = RegsCell::new();
    cell.set(f::COUNT, 0x1122_3344);
    cell.write(a::COUNT + 1, &[0xAA]).unwrap();
    assert_eq!(cell.get(f::COUNT), 0x1122_AA44);
    cell.write(a::COUNT + 2, &[0xBB, 0xCC, 0x00, 0x00, 0x00, 0xC0])
        .unwrap();
    assert_eq!(cell.get(f::COUNT), 0xCCBB_AA44);
    assert_eq!(cell.get(f::LEVEL), -2.0);
}

#[test]
fn a_write_over_several_fields_lands_each_one() {
    let cell = RegsCell::new();
    // max_ratio, mode, enabled, spare, trim: five units across a word edge.
    cell.write(a::MAX_RATIO, &[50, 1, 1, 9, 0xFE, 0xFF])
        .unwrap();
    assert_eq!(cell.get(f::MAX_RATIO), 50);
    assert_eq!(cell.get(f::MODE), Mode::Run);
    assert!(cell.get(f::ENABLED));
    assert_eq!(cell.get(f::SPARE), 9);
    assert_eq!(cell.get(f::TRIM), -2);
    // The same bytes in two pieces.
    cell.write_split(a::MAX_RATIO, &[60, 0, 0], &[8, 0x05, 0x00])
        .unwrap();
    assert_eq!(
        (
            cell.get(f::MAX_RATIO),
            cell.get(f::SPARE),
            cell.get(f::TRIM)
        ),
        (60, 8, 5)
    );
}

#[test]
fn check_then_unchecked_store_equals_write() {
    let cell = RegsCell::new();
    let (head, tail) = ([70u8, 1], [1u8, 3]);
    cell.check_split(a::MAX_RATIO, &head, &tail).unwrap();
    // SAFETY: these bytes just passed `check_split` at this address on this
    // cell and no other context touches the cell.
    unsafe { cell.store_split(a::MAX_RATIO, &head, &tail) };
    let mut got = [0u8; 4];
    cell.read(a::MAX_RATIO, &mut got).unwrap();
    assert_eq!(got, [70, 1, 1, 3]);
}

#[test]
fn check_then_unchecked_stage_equals_stage() {
    let cell = RegsCell::new();
    let mut staged = StagedWrites::<RegsCell>::new();
    let (head, tail) = ([70u8, 1], [1u8, 3]);
    cell.check_split(a::MAX_RATIO, &head, &tail).unwrap();
    // SAFETY: these bytes just passed `check_split` at this address on this
    // cell's table type.
    unsafe { cell.stage_split_unchecked(a::MAX_RATIO, &head, &tail, &mut staged) }.unwrap();
    assert_eq!(cell.get(f::MAX_RATIO), 0);
    assert!(staged.iter().eq([(a::MAX_RATIO, &[70u8, 1, 1, 3][..])]));
    cell.commit_staged(&mut staged);
    let mut got = [0u8; 4];
    cell.read(a::MAX_RATIO, &mut got).unwrap();
    assert_eq!(got, [70, 1, 1, 3]);
}

#[test]
fn a_snapshot_backs_out_the_writes_of_a_failed_message() {
    let cell = RegsCell::new();
    let mut staged = StagedWrites::<RegsCell>::new();
    cell.stage(a::MAX_RATIO, &[50], &mut staged).unwrap();
    assert_eq!(cell.get(f::MAX_RATIO), 0);

    let snap = staged.snapshot();
    cell.stage(a::SPARE, &[7], &mut staged).unwrap();
    let bad = cell.stage(a::MODE, &[9], &mut staged);
    assert_eq!(bad, Err(Error::Validation(ValidationKind::Enum)));
    staged.revert_to(&snap);

    assert!(staged.iter().eq([(a::MAX_RATIO, &[50u8][..])]));
    cell.commit_staged(&mut staged);
    assert_eq!((cell.get(f::MAX_RATIO), cell.get(f::SPARE)), (50, 0));
    assert!(staged.is_empty());
}

/// A snapshot taken before a `clear` counts two writes over one byte of
/// data. Reverting to it later must not leave the kept `mode` write naming a
/// byte that a later write fills.
#[test]
fn a_stale_snapshot_cannot_stage_an_unchecked_byte() {
    let cell = RegsCell::new();
    let mut staged = StagedWrites::<RegsCell>::new();
    cell.stage(a::SPARE, &[], &mut staged).unwrap();
    cell.stage(a::SPARE, &[0], &mut staged).unwrap();
    let stale = staged.snapshot();
    staged.clear();

    cell.stage(a::SPARE, &[0], &mut staged).unwrap();
    cell.stage(a::MODE, &[1], &mut staged).unwrap();
    staged.revert_to(&stale);
    cell.stage(a::SPARE, &[0xFF], &mut staged).unwrap();
    assert!(staged.iter().eq([
        (a::SPARE, &[0u8][..]),
        (a::MODE, &[1][..]),
        (a::SPARE, &[0xFF][..]),
    ]));
    cell.commit_staged(&mut staged);
    assert_eq!(cell.get(f::MODE), Mode::Run);
    assert_eq!(cell.get(f::SPARE), 0xFF);
}

#[test]
fn the_cell_dispatches_hooks_without_a_table_reference() {
    struct Seen(Option<u8>);
    impl Hooks for Seen {
        fn on_spare(&mut self, v: u8) {
            self.0 = Some(v);
        }
    }
    let cell = RegsCell::new();
    cell.write(a::SPARE, &[3]).unwrap();
    let mut seen = Seen(None);
    cell.run_hooks(a::SPARE, 1, &mut seen);
    assert_eq!(seen.0, Some(3));
}

/// Two writers and a reader on one cell, all safe code. Each field of up to
/// 4 bytes reads all old or all new, and a `bool` or enum byte is always one
/// of its values. Natively this passes with plain loads and stores too. The
/// Miri run is what checks the same code for a data race.
#[test]
fn any_context_reads_each_field_whole() {
    const A: u32 = 0x1111_1111;
    const B: u32 = 0xEEEE_EEEE;
    let cell = RegsCell::new();
    cell.set(f::COUNT, A);
    let rounds = if cfg!(miri) { 200 } else { 20_000 };
    std::thread::scope(|s| {
        s.spawn(|| {
            for i in 0..rounds {
                cell.set(f::COUNT, if i % 2 == 0 { B } else { A });
                cell.set(f::MODE, if i % 2 == 0 { Mode::Run } else { Mode::Idle });
            }
        });
        s.spawn(|| {
            for i in 0..rounds {
                let v = if i % 2 == 0 { A } else { B };
                cell.write(a::COUNT, &v.to_le_bytes()).unwrap();
                cell.write(a::MODE, &[(i % 2) as u8, 1]).unwrap();
            }
        });
        s.spawn(|| {
            let mut bytes = [0u8; 4];
            for _ in 0..rounds {
                let v = cell.get(f::COUNT);
                assert!(v == A || v == B, "torn field: {v:#x}");
                assert!(matches!(cell.get(f::MODE), Mode::Idle | Mode::Run));
                cell.read(a::COUNT, &mut bytes).unwrap();
                let v = u32::from_le_bytes(bytes);
                assert!(v == A || v == B, "torn read: {v:#x}");
            }
        });
    });
}
