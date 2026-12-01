//! A `no_std` register table, derived from plain `#[repr(C)]` structs.
//!
//! A register table is a block of memory in a device that a host reads and
//! writes by address and length. This crate also calls it a control table.
//! Each address
//! holds a typed field. Some fields are read-only, some only take certain
//! values, and some writes should wait and be applied together later. This
//! crate builds that table from a few structs and four derive macros. The
//! firmware code reads and sets the fields by name, and the host uses the same
//! bytes by address.
//!
//! It is built for small chips that run a fast control loop, where the main
//! loop and the interrupt handlers all use the same table. No call takes a
//! lock, and reading or setting a field is one load or one store. The
//! [Design choices](#design-choices) section at the end has the full contract.
//!
//! # The model
//!
//! There are four layers, from small to big.
//!
//! - A **field** is one named value with a fixed address, like a `u16` or a
//!   `bool`. It can be read-only, and it can carry rules that a write must
//!   pass.
//! - A **block** is a `#[repr(C)]` struct of fields with `#[derive(Block)]`.
//!   It groups the fields that belong together.
//! - A **section** is a `#[repr(C)]` struct of blocks with
//!   `#[derive(Section)]`. It sits at a fixed base address and has a fixed
//!   size, so it can leave room to grow.
//! - A **table** is a `#[repr(C)]` struct of sections with `#[derive(Table)]`.
//!   The sections follow each other in the table, and each section's base
//!   address is its byte offset in the table.
//!
//! The **register map** is the table seen as a flat run of bytes, from address
//! 0 to the table size. The host only sees the register map.
//!
//! For a table struct `Regs`, the derives generate:
//!
//! - `Regs` itself, which stays a plain struct. It can be owned, borrowed and
//!   changed like any other struct. The derive adds `as_bytes`,
//!   `share` and `dispatch_events` to it.
//! - `RegsCell`, which holds a `Regs` that several contexts share, for example
//!   in a `static`. Every method on it takes `&self`. It has `get` and `set`
//!   for typed access from firmware code, and it implements [`RegisterMap`],
//!   so it has the byte methods of [`RegisterFile`] (`read`, `write`, `stage`,
//!   `commit_staged` and the rest) for the host side.
//! - An `addr` module next to the table, with one `u16` constant per field,
//!   for example `addr::config::limits::MAX_RATIO`.
//! - A `field` module next to the table, with one [`Field`] token per field,
//!   for example `field::config::limits::MAX_RATIO`. A token is what `get` and
//!   `set` take.
//! - `Regs::FIELDS`, a list of [`FieldDesc`] (name, address, width, kind,
//!   bounds) that a host tool can export.
//! - `const fn new()` on every block, section and table, and on the cell.
//!
//! [`Enum`] derives the list of valid values for a `#[repr(u8)]` enum, so an
//! enum field refuses any other byte. With the `bitflags` feature, `Flags`
//! makes a `bitflags` type a field, and the host can only set the bits the
//! type defines. [Flags and bit fields](#flags-and-bit-fields) has the
//! details.
//!
//! The derives check the layout at compile time. A struct with padding, a
//! section whose size does not match its `size`, or a section whose `base` is
//! not its offset in the table fails the build. Each derive's docs list its
//! attributes and its errors.
//!
//! # Quick start
//!
//! ```
//! use control_table::{Block, Enum, Error, RegisterFile, Table, ValidationKind};
//!
//! #[repr(u8)]
//! #[derive(Copy, Clone, PartialEq, Debug, Enum)]
//! pub enum Mode {
//!     Idle = 0,
//!     Run = 1,
//! }
//!
//! #[repr(C)]
//! #[derive(Block)]
//! pub struct Limits {
//!     #[ct_field(access = ro)]
//!     pub model: u16,
//!     #[ct_field(le = 100u8)]
//!     pub max_ratio: u8,
//!     pub mode: Mode,
//! }
//!
//! // The Table derive looks for each section's `addr` and `field` modules in
//! // a module named after the table field, so each section goes in its own
//! // module.
//! mod config {
//!     use super::Limits;
//!     use control_table::Section;
//!
//!     #[repr(C)]
//!     #[derive(Section)]
//!     #[ct_section(base = 0x0000, size = 4)]
//!     pub struct Config {
//!         pub limits: Limits,
//!     }
//! }
//!
//! #[repr(C)]
//! #[derive(Table)]
//! #[ct_table(size = 4)]
//! pub struct Regs {
//!     pub config: config::Config,
//! }
//!
//! static REGS: RegsCell = RegsCell::new();
//!
//! fn main() {
//!     let a = addr::config::limits::MAX_RATIO;
//!
//!     REGS.write(a, &[80]).unwrap();
//!     assert_eq!(REGS.get(field::config::limits::MAX_RATIO), 80);
//!
//!     let too_big = REGS.write(a, &[200]);
//!     assert_eq!(too_big, Err(Error::ValidationError(ValidationKind::Compare)));
//!
//!     let read_only = REGS.write(addr::config::limits::MODEL, &[1, 0]);
//!     assert_eq!(read_only, Err(Error::AccessError));
//! }
//! ```
//!
//! The generated code names this crate as `::control_table`, so a project
//! depends on it under that name and does not rename it in `Cargo.toml`.
//! `control-table-derive` needs no dependency entry of its own.
//!
//! # Laying out a table
//!
//! - Put `#[repr(C)]` on every block, section and table. Put `#[repr(u8)]` and
//!   `#[derive(Copy, Clone)]` on every enum.
//! - Leave no padding. Order the fields so each one is naturally aligned, or
//!   fill the gaps with reserved fields like `_rsvd: [u8; 3]` marked
//!   `#[ct_field(skip)]`. The derives refuse padding because the host can read
//!   every byte, and padding bytes are not initialized.
//! - For room to grow, give a section a `size` larger than its blocks, and fill
//!   the rest with a `#[ct_section(skip)]` tail array. The table works the same
//!   way with `#[ct_table(skip)]`.
//! - Put each section struct in its own module, named after the table field
//!   that holds it, next to the table. The Table derive re-exports
//!   `<field>::addr` and `<field>::field` from there.
//! - In a section's module, bring each block type into scope by its bare name
//!   (`use super::Limits;`).
//! - Give every block struct a name that is unique in its crate. Each block
//!   defines a hidden `#[macro_export]` macro named after the crate and the
//!   block, and two blocks with the same name clash.
//! - Addresses are `u16`, so a table holds at most 65535 bytes.
//!
//! A block field can be an integer (`u8` to `u128`, `i8` to `i128`, `usize`,
//! `isize`), `f32`, `f64`, `bool`, an [`Enum`] type, a `Flags` type, or an
//! array of those. Fixed-width types are the better choice, since `usize`
//! changes the layout from one target to another. The fields that the firmware
//! shares between contexts are best kept at 4 bytes or less, since those are
//! the ones that move whole (see [What a reader sees](#what-a-reader-sees)).
//!
//! # Flags and bit fields
//!
//! A register often holds a set of flags, like the faults the firmware has
//! seen, or a few small values packed into one integer. There is a way to
//! give each of them its own type.
//!
//! ## Flag sets
//!
//! Turn on the `bitflags` feature, add `bitflags` 2 to the project's
//! `Cargo.toml`, and put `Flags` in the derive list inside a `bitflags!` block.
//! The type is then a field type like an enum, and a field of it needs no
//! attribute.
//!
//! ```
//! # #[cfg(feature = "bitflags")]
//! # mod example {
//! use bitflags::bitflags;
//! use control_table::{Block, Error, Flags, RegisterFile, Table, ValidationKind};
//!
//! bitflags! {
//!     #[derive(Copy, Clone, PartialEq, Eq, Debug, Flags)]
//!     pub struct Fault: u8 {
//!         const OVER_CURRENT = 1 << 0;
//!         const OVER_TEMP = 1 << 1;
//!         const STALL = 1 << 2;
//!     }
//! }
//!
//! #[repr(C)]
//! #[derive(Block)]
//! pub struct Status {
//!     #[ct_field(access = ro)]
//!     pub fault: Fault,
//!     pub fault_mask: Fault,
//! }
//! # mod status {
//! #     use super::Status;
//! #     use control_table::Section;
//! #     #[repr(C)]
//! #     #[derive(Section)]
//! #     #[ct_section(base = 0, size = 2)]
//! #     pub struct StatusSection {
//! #         pub status: Status,
//! #     }
//! # }
//! # #[repr(C)]
//! # #[derive(Table)]
//! # #[ct_table(size = 2)]
//! # pub struct Regs {
//! #     pub status: status::StatusSection,
//! # }
//!
//! static REGS: RegsCell = RegsCell::new();
//!
//! # pub fn main() {
//! use addr::status::status as a;
//! use field::status::status as f;
//!
//! // The host turns on two faults. Bit 3 is not a fault, so that write is
//! // refused.
//! REGS.write(a::FAULT_MASK, &[0b011]).unwrap();
//! let refused = REGS.write(a::FAULT_MASK, &[0b1000]);
//! assert_eq!(refused, Err(Error::ValidationError(ValidationKind::Compare)));
//!
//! // The firmware reads and sets the fields as `Fault`.
//! let mask = REGS.get(f::FAULT_MASK);
//! assert_eq!(mask, Fault::OVER_CURRENT | Fault::OVER_TEMP);
//! REGS.set(f::FAULT, Fault::OVER_TEMP & mask);
//! # }
//! # }
//! # fn main() {
//! #     #[cfg(feature = "bitflags")]
//! #     example::main();
//! # }
//! ```
//!
//! A field of a `Flags` type works like this:
//!
//! - The host cannot set a bit the type does not define. A write with such a
//!   bit is refused with [`ValidationKind::Compare`]. The type defines the
//!   bits of every flag it declares, named or not.
//! - `get` returns the type and `set` takes it. Each is one load or one
//!   store, the same as for an integer of that width.
//! - The firmware can store any bits, unknown ones too, and the host reads
//!   them back. `bitflags` keeps unknown bits as part of the value, so this
//!   is never undefined behavior.
//! - A read-only field has no rule. A writable one has one compare rule, or
//!   one per element of an array.
//! - The field's descriptor has the kind [`FieldKind::Flags`], with the name
//!   and bits of each named flag, so a host tool can print the names.
//!
//! `bits = mask` on the field replaces the type's mask, and `max_ones = n`
//! adds a rule. A flags field takes no other compare key. If the host should
//! be able to write any bits, add `const _ = !0;` to the type. That is how
//! `bitflags` says that the bits are defined somewhere else, and the field
//! then gets no rule at all.
//!
//! Without the feature, use one integer field with `bits = mask` for a set of
//! flags. The host's write check is the same, but `get` returns the integer
//! and the descriptor has no flag names.
//!
//! ## Packed bit fields
//!
//! For a few small values in one integer, like two gains in a `u16`, keep the
//! field an integer and name the packed type with `as`. `get` and `set` then
//! take and return that type, and convert with `From`. Everything else sees
//! the integer. That is the plain table, the rules, the descriptor and the
//! hooks.
//!
//! ```
//! use bitfield_struct::bitfield;
//! use control_table::{Block, RegisterFile, Table};
//!
//! #[bitfield(u16)]
//! pub struct Gains {
//!     pub p: u8,
//!     pub d: u8,
//! }
//!
//! #[repr(C)]
//! #[derive(Block)]
//! pub struct Tuning {
//!     #[ct_field(as = Gains)]
//!     pub gains: u16,
//! }
//! # mod tuning {
//! #     use super::Tuning;
//! #     use control_table::Section;
//! #     #[repr(C)]
//! #     #[derive(Section)]
//! #     #[ct_section(base = 0, size = 2)]
//! #     pub struct TuningSection {
//! #         pub tuning: Tuning,
//! #     }
//! # }
//! # #[repr(C)]
//! # #[derive(Table)]
//! # #[ct_table(size = 2)]
//! # pub struct Regs {
//! #     pub tuning: tuning::TuningSection,
//! # }
//!
//! # fn main() {
//! let regs = RegsCell::new();
//! let f = field::tuning::tuning::GAINS;
//!
//! regs.set(f, Gains::new().with_p(12).with_d(3));
//! assert_eq!(regs.get(f).p(), 12);
//!
//! // The host and the plain table see the `u16`.
//! let mut bytes = [0u8; 2];
//! regs.read(addr::tuning::tuning::GAINS, &mut bytes).unwrap();
//! assert_eq!(bytes, [12, 3]);
//! assert_eq!(regs.into_inner().tuning.tuning.gains, 0x030C);
//! # }
//! ```
//!
//! A type from `bitfield-struct`, or from `modular-bitfield` with
//! `#[repr(u16)]`, already converts both ways. For another type, write
//! `From<u16> for Gains` and `From<Gains> for u16` by hand. The build fails
//! if either one is missing.
//!
//! The table holds the integer and not the packed type, because a host can
//! write any integer the rules let through. The derive knows the packed type
//! only by name, so it cannot check that every such integer is a valid value
//! of that type.
//!
//! # Two ways to hold a table
//!
//! There are two ways to hold a table, and the choice depends on who uses
//! it.
//!
//! The **plain table** is the `Regs` struct itself. Use it when one context
//! owns the table, or when the caller guards it with a lock of its own, like a
//! `critical_section::Mutex<RefCell<Regs>>`. Its fields are read and changed
//! with ordinary borrows, the same as any other struct. `as_bytes` returns the
//! register map as a byte array. `share` takes `&mut self` and returns a
//! `&RegsCell` for as long as that borrow lasts, so the host-side byte methods
//! work on a plain table too.
//!
//! ```
//! # use control_table::{Block, Error, RegisterFile, Table, ValidationKind};
//! # #[repr(C)]
//! # #[derive(Block)]
//! # pub struct Limits {
//! #     #[ct_field(access = ro)]
//! #     pub model: u16,
//! #     #[ct_field(le = 100u8)]
//! #     pub max_ratio: u8,
//! #     pub spare: u8,
//! # }
//! # mod config {
//! #     use super::Limits;
//! #     use control_table::Section;
//! #     #[repr(C)]
//! #     #[derive(Section)]
//! #     #[ct_section(base = 0, size = 4)]
//! #     pub struct Config {
//! #         pub limits: Limits,
//! #     }
//! # }
//! # #[repr(C)]
//! # #[derive(Table)]
//! # #[ct_table(size = 4)]
//! # pub struct Regs {
//! #     pub config: config::Config,
//! # }
//! # fn main() {
//! let mut regs = Regs::new();
//! regs.config.limits.model = 0x0102;
//! assert_eq!(regs.as_bytes(), &[0x02, 0x01, 0, 0]);
//!
//! // The byte methods run the same checks on a plain table.
//! let a = addr::config::limits::MAX_RATIO;
//! regs.share().write(a, &[80]).unwrap();
//! let too_big = regs.share().write(a, &[200]);
//! assert_eq!(too_big, Err(Error::ValidationError(ValidationKind::Compare)));
//! assert_eq!(regs.config.limits.max_ratio, 80);
//! # }
//! ```
//!
//! The **shared cell** is `RegsCell`. Use it when the main loop and interrupt
//! handlers use the same table without a lock. Put it in a `static`. Every
//! method takes `&self`, and no method hands out a reference into the table.
//! The firmware reads and sets fields with `get` and `set`, and the host side
//! goes through the byte methods. [What a reader sees](#what-a-reader-sees)
//! explains what a context that interrupts another one gets.
//!
//! A table can move between the two. `RegsCell::from_table` wraps a plain table
//! in a cell, `into_inner` takes it back out, and `get_mut` borrows the plain
//! table through a `&mut RegsCell`.
//!
//! # Reading and setting a field
//!
//! The firmware reads and sets fields by name with `get` and `set` on the
//! cell, and a [`Field`] token from the generated `field` module. A token
//! knows the field's address and type, so `get` returns a value of the
//! field's own type and `set` takes one. Each call is one load or one store
//! of the whole field.
//!
//! `get` and `set` do not run the access checks or the rules. Read-only and
//! compare rules are for the host, and the firmware can set any field. Rust's
//! types already keep a `bool` or enum field valid.
//!
//! ```
//! # use control_table::{Block, RegisterFile, Table};
//! # #[repr(C)]
//! # #[derive(Block)]
//! # pub struct Limits {
//! #     #[ct_field(access = ro)]
//! #     pub model: u16,
//! #     #[ct_field(le = 100u8)]
//! #     pub max_ratio: u8,
//! #     pub enabled: bool,
//! #     pub points: [u16; 2],
//! # }
//! # mod config {
//! #     use super::Limits;
//! #     use control_table::Section;
//! #     #[repr(C)]
//! #     #[derive(Section)]
//! #     #[ct_section(base = 0, size = 8)]
//! #     pub struct Config {
//! #         pub limits: Limits,
//! #     }
//! # }
//! # #[repr(C)]
//! # #[derive(Table)]
//! # #[ct_table(size = 8)]
//! # pub struct Regs {
//! #     pub config: config::Config,
//! # }
//! static REGS: RegsCell = RegsCell::new();
//!
//! # fn main() {
//! use field::config::limits as f;
//!
//! // The firmware sets a read-only field. The host cannot write it.
//! REGS.set(f::MODEL, 0x0102);
//! REGS.set(f::ENABLED, true);
//! assert_eq!(REGS.get(f::MODEL), 0x0102);
//! assert!(REGS.get(f::ENABLED));
//!
//! // An array field gives a token per element.
//! for (i, point) in f::POINTS.elems().enumerate() {
//!     REGS.set(point, 100 * i as u16);
//! }
//! assert_eq!(REGS.get(f::POINTS.at(1).unwrap()), 100);
//!
//! // The host sees the same bytes by address.
//! let mut bytes = [0u8; 2];
//! REGS.read(addr::config::limits::MODEL, &mut bytes).unwrap();
//! assert_eq!(bytes, [0x02, 0x01]);
//! # }
//! ```
//!
//! A token for an array field has [`at`](Field::at), which returns the token
//! of one element, and [`elems`](Field::elems), which walks them all.
//! [`addr`](Field::addr) returns the same address as the field's `addr`
//! constant.
//!
//! `get` and `set` take a field of 1, 2 or 4 bytes. Those are the [`Scalar`]
//! types `u8`, `i8`, `u16`, `i16`, `u32`, `i32`, `f32` and `bool`, and every
//! [`Enum`] and `Flags` type. A wider field, like a `u64`, has a token too,
//! but `get` and `set` refuse it at compile time. Such a field is read with
//! the byte methods instead.
//!
//! A token only works on a cell whose table holds the token's section. A
//! token from one table does not compile against another table's cell.
//!
//! # Reading and writing bytes
//!
//! [`RegisterFile`] gives the cell a memory-like interface for the host side.
//! [`read`](RegisterFile::read) copies the bytes at an address into the
//! caller's buffer. [`write`](RegisterFile::write) checks the bytes, then
//! stores them. A write is refused, and the table is left untouched, in these
//! cases, checked in this order:
//!
//! 1. The span goes past the end of the map ([`Error::OutOfRange`]).
//! 2. The span touches a byte that is not writable, like a read-only field, a
//!    skipped field or a reserved tail ([`Error::AccessError`]).
//! 3. A rule on a field that the span covers fails
//!    ([`Error::ValidationError`]). Enum and `bool` rules run first, then the
//!    compare rules, each in address order. The first failure is returned.
//!
//! A write can start or end in the middle of a field. The rules then check the
//! whole field, with the new bytes on top of the bytes already there. The
//! store works the same way. It loads the field, lays the new bytes over it
//! and stores the field whole.
//!
//! `read` and `write` move each field of up to 4 bytes with one load or one
//! store of the field's own width. So a host write never splits a field that
//! a typed `get` in another context reads, and the other way around.
//!
//! The rules run only for the fields a write covers. A rule like
//! `target <= max_ratio` is checked when `target` is written. Writing a lower
//! `max_ratio` later does not check `target` again.
//!
//! [`span`](RegisterFile::span) returns a bounds-checked raw pointer to the
//! bytes at an address, for DMA or for a copy that the caller arranges. Reading
//! through it is `unsafe`, and its rule is in
//! [Design choices](#fast-paths-with-a-manual-rule).
//!
//! The `_split` methods ([`write_split`](RegisterFile::write_split),
//! [`stage_split`](RegisterFile::stage_split)) take the source bytes in two
//! pieces, `head` then `tail`. The bytes come in two pieces when a message
//! read out of a ring buffer wraps around the end.
//! [`check_split`](RegisterFile::check_split) and
//! [`store_split`](RegisterFile::store_split) are the two halves of
//! `write_split`, for when the caller needs to do something between the check
//! and the store. `store_split` is `unsafe`. It stores with fewer instructions
//! than `write`, and it has a rule the caller keeps (see
//! [Design choices](#fast-paths-with-a-manual-rule)).
//!
//! # Staged writes
//!
//! A staged write is checked now and stored later. [`RegisterFile::stage`]
//! runs the same checks as `write`, then copies the bytes into a
//! [`StagedWrites`] buffer instead of the table.
//! [`RegisterFile::commit_staged`] stores every staged write, oldest first,
//! and empties the buffer. Use it for a group of writes that should take
//! effect together.
//!
//! A [`Snapshot`] marks a point in the buffer.
//! [`StagedWrites::revert_to`] drops everything staged after it. This is the
//! way to back out of a message that fails halfway through.
//!
//! ```
//! # use control_table::{Block, Error, RegisterFile, StagedWrites, Table, ValidationKind};
//! # #[repr(C)]
//! # #[derive(Block)]
//! # pub struct Limits {
//! #     #[ct_field(le = 100u8)]
//! #     pub max_ratio: u8,
//! #     pub id: u8,
//! # }
//! # mod config {
//! #     use super::Limits;
//! #     use control_table::Section;
//! #     #[repr(C)]
//! #     #[derive(Section)]
//! #     #[ct_section(base = 0, size = 2)]
//! #     pub struct Config {
//! #         pub limits: Limits,
//! #     }
//! # }
//! # #[repr(C)]
//! # #[derive(Table)]
//! # #[ct_table(size = 2)]
//! # pub struct Regs {
//! #     pub config: config::Config,
//! # }
//! # fn main() {
//! use addr::config::limits::{ID, MAX_RATIO};
//!
//! let regs = RegsCell::new();
//! let mut staged = StagedWrites::new();
//!
//! regs.stage(MAX_RATIO, &[50], &mut staged).unwrap();
//! assert_eq!(regs.get(field::config::limits::MAX_RATIO), 0); // not stored yet
//!
//! // A second message stages one good write, then a bad one. Back out of
//! // the whole message.
//! let snap = staged.snapshot();
//! regs.stage(ID, &[7], &mut staged).unwrap();
//! let bad = regs.stage(MAX_RATIO, &[200], &mut staged);
//! assert_eq!(bad, Err(Error::ValidationError(ValidationKind::Compare)));
//! staged.revert_to(&snap);
//!
//! regs.commit_staged(&mut staged);
//! let mut bytes = [0u8; 2];
//! regs.read(MAX_RATIO, &mut bytes).unwrap();
//! assert_eq!(bytes, [50, 0]);
//! assert!(staged.is_empty());
//! # }
//! ```
//!
//! Each staged write is checked against the table as it is when the write is
//! staged.
//! It does not see writes staged before it, and `commit_staged` does not check
//! again. So two staged writes that each pass a cross-field rule alone can
//! still break it together.
//!
//! A `StagedWrites` buffer carries the type of the table it was staged on.
//! Only that table type can stage into it and commit it.
//!
//! The buffer has a fixed size (see [Build-time settings](#build-time-settings)).
//! When it is full, `stage` returns [`Error::StagingFull`] and stages nothing.
//!
//! # Write hooks
//!
//! A hook is a method on a user-defined trait that gets the new value of a
//! field after a write. Tag the field with `#[ct_field(hook = method)]` and
//! name the trait with `#[ct_block(hooks = Trait)]`. Add `hooks = Trait` to the
//! section and the table that hold the block too.
//!
//! The crate does not call hooks on its own. After a write or a commit, call
//! `dispatch_events(addr, len, &mut hooks)` on the cell, or on the plain table,
//! with the span that was written. Every hooked field that overlaps the span
//! gets its method called with the field's value. The `hooks` example in the
//! repository has the full setup, and the [`Block`] derive docs have the
//! attribute details.
//!
//! ```
//! # use control_table::{Block, RegisterFile, Table};
//! pub trait Hooks {
//!     fn on_mode(&mut self, v: u8);
//! }
//!
//! #[repr(C)]
//! #[derive(Block)]
//! #[ct_block(hooks = Hooks)]
//! pub struct Drive {
//!     #[ct_field(hook = on_mode)]
//!     pub mode: u8,
//!     pub spare: u8,
//! }
//! # mod control {
//! #     use super::Drive;
//! #     use control_table::Section;
//! #     #[repr(C)]
//! #     #[derive(Section)]
//! #     #[ct_section(base = 0, size = 2, hooks = super::Hooks)]
//! #     pub struct Control {
//! #         pub drive: Drive,
//! #     }
//! # }
//! # #[repr(C)]
//! # #[derive(Table)]
//! # #[ct_table(size = 2, hooks = Hooks)]
//! # pub struct Regs {
//! #     pub control: control::Control,
//! # }
//!
//! struct Seen(Option<u8>);
//!
//! impl Hooks for Seen {
//!     fn on_mode(&mut self, v: u8) {
//!         self.0 = Some(v);
//!     }
//! }
//!
//! # fn main() {
//! let regs = RegsCell::new();
//! let a = addr::control::drive::MODE;
//! regs.write(a, &[3]).unwrap();
//!
//! let mut seen = Seen(None);
//! regs.dispatch_events(a, 1, &mut seen);
//! assert_eq!(seen.0, Some(3));
//! # }
//! ```
//!
//! # Descriptors for a host tool
//!
//! `Regs::FIELDS` is a `const` array of [`FieldDesc`], one per field that is
//! not skipped, in address order. It has each field's name, table address,
//! width, whether the host can write it, its [`FieldKind`] (with the variant
//! names of an enum or the flag names of a `Flags` type) and the `min` and
//! `max` from its compare rules. A host
//! tool can walk it to print a register list or generate a client.
//!
//! A `const` is only placed in the binary where code uses it. If the firmware
//! never reads `FIELDS`, the descriptors take no flash.
//!
//! # The host side
//!
//! The `host` feature adds the `host` module. It writes a
//! table's descriptors to a JSON file and reads that file back in a host
//! tool. It needs `std` and brings in `serde` and `serde_json`, so leave it
//! off in the firmware build.
//!
//! The export is a few lines in the crate that defines the table:
//!
//! ```no_run
//! # #[cfg(feature = "host")]
//! # mod example {
//! # use control_table::{Block, Table};
//! # #[repr(C)]
//! # #[derive(Block)]
//! # pub struct Limits {
//! #     pub max_ratio: u8,
//! # }
//! # mod config {
//! #     use super::Limits;
//! #     use control_table::Section;
//! #     #[repr(C)]
//! #     #[derive(Section)]
//! #     #[ct_section(base = 0, size = 1)]
//! #     pub struct Config {
//! #         pub limits: Limits,
//! #     }
//! # }
//! # #[repr(C)]
//! # #[derive(Table)]
//! # #[ct_table(size = 1)]
//! # pub struct Regs {
//! #     pub config: config::Config,
//! # }
//! use control_table::host::{self, Descriptor};
//!
//! # pub fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let json = host::to_json(&Descriptor::new(&Regs::FIELDS, size_of::<Regs>()))?;
//! std::fs::write("regs.json", json)?;
//! # Ok(())
//! # }
//! # }
//! # fn main() {
//! #     #[cfg(feature = "host")]
//! #     example::main().unwrap();
//! # }
//! ```
//!
//! They can go in an example, a small `bin` target or a test. The crate has
//! no command line tool for this, because `FIELDS` is a constant of the table
//! type and the program that reads it has to be built together with the
//! table. The `export` example in the repository is a full program.
//!
//! When the JSON file is checked in, a test can make sure it stays in step with
//! the table. `host::check_file` compares the file with a fresh export and
//! fails with the first line that differs:
//!
//! ```no_run
//! # #[cfg(feature = "host")]
//! # mod example {
//! # use control_table::{Block, Table};
//! # #[repr(C)]
//! # #[derive(Block)]
//! # pub struct Limits {
//! #     pub max_ratio: u8,
//! # }
//! # mod config {
//! #     use super::Limits;
//! #     use control_table::Section;
//! #     #[repr(C)]
//! #     #[derive(Section)]
//! #     #[ct_section(base = 0, size = 1)]
//! #     pub struct Config {
//! #         pub limits: Limits,
//! #     }
//! # }
//! # #[repr(C)]
//! # #[derive(Table)]
//! # #[ct_table(size = 1)]
//! # pub struct Regs {
//! #     pub config: config::Config,
//! # }
//! use control_table::host::{self, Descriptor};
//!
//! #[test]
//! fn regs_json_is_fresh() {
//!     let json = host::to_json(&Descriptor::new(&Regs::FIELDS, size_of::<Regs>())).unwrap();
//!     host::check_file("regs.json", &json).unwrap();
//! }
//! # }
//! # fn main() {}
//! ```
//!
//! The descriptor types derive `Serialize` and `Deserialize`, so they work
//! with any serde format and not only JSON. The file can also carry extra
//! keys, like a model name or a firmware version. To add them, make a struct
//! with those keys and with `table_size` and `fields` from the
//! `host::Descriptor`, derive `Serialize` on it (with `serde` added to the
//! project's `Cargo.toml`) and pass it to `host::to_json`. The reader skips
//! keys it does not know, so that file still parses as a plain descriptor.
//!
//! In the host tool, `host::Descriptor::parse` reads the file and `field`
//! finds a field by name. Then `host::decode` turns the bytes read from the
//! device into a `host::Value`, and `host::encode` turns a value into the
//! bytes to write. Both follow the field's kind. A `Flags` field is read and
//! written as an unsigned integer, and the descriptor has the flag names.
//!
//! # Design choices
//!
//! This crate is built for small chips that run a fast control loop. Therefore
//! no call takes a lock, masks interrupts or waits, and a typed field access
//! compiles to one load or one store. The rest of this section is the contract
//! that comes out of that choice. Every safe method on the cell can be called
//! from any context, interrupt handlers included.
//!
//! ## What a reader sees
//!
//! The cell moves every field of 1, 2 or 4 bytes with one atomic load or one
//! atomic store of the field's own width. That holds for `get` and `set`, and
//! for the byte methods `read`, `write`, `write_split` and `commit_staged`.
//! So a reader that interrupts a writer sees each such field either all old
//! or all new. Two fields can come from different moments, for example when a
//! write happens between the reader's two loads. An array moves one element
//! at a time. A field wider than 4 bytes, like a `u64`, moves in 4-byte
//! pieces, so a reader can see it half written.
//!
//! The loads and stores are `Relaxed` atomics, and there are no fences. Each
//! field still moves whole on a chip with more than one core. However, they
//! put no order between two fields.
//!
//! ## What the types refuse
//!
//! Safe code cannot do any of these. Each one fails to compile or fails the
//! build:
//!
//! - Hold a reference into a shared table. The cell hands out none, so no
//!   `&` can point at memory that another context changes.
//! - Make a second borrow of a plain table while a `&mut` to it is alive, for
//!   example a write through `share` while the bytes from `as_bytes` are
//!   still held. The borrow checker refuses it.
//! - Keep the bytes from `read` across a write. `read` copies them into the
//!   caller's buffer.
//! - Put a byte that is not one of its values into a `bool` or enum field, or
//!   into an element of a `bool` or enum array. Every safe byte method runs
//!   the field's rule first, and `set` takes a value of the field's type.
//! - Use a field type that is not a primitive, an [`Enum`] type or a `Flags`
//!   type. The Block derive refuses it. The `Flags` derive checks that every
//!   bit pattern of its type is a valid value. An `as = Type` field keeps the
//!   integer in the table, so the table never holds the packed type.
//! - Commit writes staged on one table type to another table type.
//! - Use a field token on a table that does not hold its section.
//! - Call `get` or `set` with a field wider than 4 bytes.
//! - Write a layout or an enum description by hand. [`RegisterMap`],
//!   [`HasAllowed`], [`Scalar`] and [`SectionOf`] are `unsafe` traits, and
//!   only the derives implement them.
//! - Compare a field against another field (`le = &addr`, and the like) that
//!   is not one field of the same width. The Table derive fails the build.
//!
//! ## Fast paths with a manual rule
//!
//! In a few places Rust's types cannot express a fast path that firmware
//! needs. There the crate keeps the fast path, marks it `unsafe` and
//! documents the rule. The compiler cannot check these rules. This is the full
//! list:
//!
//! - [`RegisterFile::store_split`] stores bytes without any check, with one
//!   store per naturally aligned unit of 1, 2 or 4 bytes. That takes fewer
//!   instructions than the store in `write`, which goes field by field. The
//!   caller passes only bytes that passed
//!   [`check_split`](RegisterFile::check_split) at the same address on the same
//!   table type and have not changed since. The caller uses it only where a
//!   typed access of another width cannot overlap one of its stores. A 4-byte
//!   store can cover two 2-byte fields, and a 1-byte store can cover part of a
//!   wider field. On a single-core chip this holds, since each unit is one
//!   store instruction and an interrupt cannot split an instruction. Rust's
//!   memory model does not cover this case, so it is a rule about the machine.
//! - [`RegisterFile::stage_split_unchecked`] stages bytes without any
//!   check, for firmware that ran `check_split` on a frame and decides
//!   afterwards whether to store or to stage it. The caller passes only bytes
//!   that passed `check_split` at the same address on the same table type and
//!   have not changed since.
//! - The cell's `as_ptr` and [`RegisterMap::base`] return a raw pointer to
//!   the table. The caller makes a reference into the table, shared or
//!   `&mut`, only while no other context can touch it, for example before
//!   interrupts are on. It never stores a byte that is not one of the values
//!   of its `bool` or enum field. It loads or stores a field that another
//!   context can access with one access of that field's width, like
//!   `AtomicU16::from_ptr(p).load(Ordering::Relaxed)`.
//! - [`RegisterFile::span`] returns a raw pointer to a run of bytes. The
//!   caller reads it with DMA or with one load per field, and never turns it
//!   into a slice while a store can happen.
//! - [`RegisterMap`], [`HasAllowed`], [`Scalar`] and [`SectionOf`] are
//!   `unsafe` traits, and so is the hidden `TypeRules` that the `Enum` and
//!   `Flags` derives implement. The hidden functions `Field::new`, `View::new`,
//!   `View::new_split`, `View::read_fixed`, `rules::check_cmp` and
//!   `rules::check_allowed` are `unsafe fn`. The checks and the typed access
//!   trust what these say. They are for the derives' generated code only, so
//!   no other code implements or calls them.
//!
//! ## Rules about meaning
//!
//! The last rules are about what the values mean. Nothing checks them, and
//! getting one wrong gives a wrong value, never undefined behavior.
//!
//! - When two contexts store the same field, the last store wins.
//! - `get` followed by `set` is two steps, and a store from another context
//!   between them is lost. Many small chips have no compare-and-swap, so the
//!   crate has no `update` method. The caller keeps each field's
//!   read-modify-write in one context, or guards it with its own lock.
//! - A host write that covers part of a 2 or 4 byte field is two steps too.
//!   `write` loads the field, lays the new bytes over it and stores it whole.
//! - A compare rule between two fields, like `target <= max`, is checked only
//!   when its own field is written. It is not checked again when the other
//!   field changes, and not at `commit_staged`. So the pair can end up
//!   breaking the rule.
//! - A typed `set` runs no host rule. The firmware can set a read-only field,
//!   or a value past a compare bound.
//! - A value that spans several fields, like a position and the time it was
//!   taken, needs a sequence count or an ownership rule that the caller
//!   provides.
//! - The crate calls no hook by itself. The caller calls `dispatch_events`
//!   after a write or a commit.
//!
//! ## Limits
//!
//! - Each host-writable `bool` or enum byte uses one of the table's 255 enum
//!   rule slots, so an array of them uses one per element. Compare rules have
//!   their own 255 slots, and each host-writable `Flags` field, or element
//!   of a `Flags` array, uses one of them. A table that needs more fails the
//!   build. A set of flags is best held in a `Flags` type or in one integer
//!   field with `bits`, rather than in an array of `bool`, since either takes
//!   one compare rule.
//! - A `Flags` type is 1, 2 or 4 bytes. The `as` option works on `u8`,
//!   `u16`, `u32`, `i8`, `i16` and `i32` fields and arrays of them.
//! - The cell needs 32-bit atomic load and store on the target, with
//!   `AtomicU16` and `AtomicU32` aligned like `u16` and `u32`. The Table
//!   derive checks the alignment at build time. A target without 32-bit
//!   atomics, like AVR or MSP430, cannot build the crate.
//!
//! # Features
//!
//! - `defmt` derives `defmt::Format` for [`Error`] and [`ValidationKind`].
//! - `bitflags` adds the `Flags` derive, which makes a `bitflags` type a
//!   table field (see [Flag sets](#flag-sets)).
//! - `host` adds the `host` module, which exports
//!   descriptors to JSON, reads them back and codes field values (see
//!   [The host side](#the-host-side)). It needs `std`.
//! - `fn-align` (nightly) aligns the hot read and write functions to 4 bytes.
//!   It is for chips where the time to fetch a function depends on where it
//!   starts.
//!
//! No feature is on by default.
//!
//! # Build-time settings
//!
//! The [`StagedWrites`] buffer is a fixed size. Two environment variables set
//! it when this crate is compiled:
//!
//! - `CONTROL_TABLE_STAGE_DATA_CAP` is the total bytes of staged data
//!   ([`STAGE_DATA_CAP`], 256 by default). It must hold the largest single
//!   staged write.
//! - `CONTROL_TABLE_STAGE_ENTRY_CAP` is the number of staged writes
//!   ([`STAGE_ENTRY_CAP`], 16 by default).
//!
//! The values are decimal integers. They are set in `.cargo/config.toml` of
//! the project being built:
//!
//! ```toml
//! [env]
//! CONTROL_TABLE_STAGE_DATA_CAP = "512"
//! CONTROL_TABLE_STAGE_ENTRY_CAP = "32"
//! ```
//!
//! There is one value per build, shared by every table in it. The data cap
//! must stay at 65535 or below, since the buffer stores offsets as `u16`.
//!
//! # Toolchain
//!
//! The crate builds on stable Rust, edition 2024. The minimum version is in
//! `rust-version` in `Cargo.toml`. Only the `fn-align` feature needs
//! nightly. The target needs 32-bit atomic load and store (see
//! [Limits](#limits)).

#![no_std]
#![cfg_attr(feature = "fn-align", feature(fn_align))]

#[cfg(feature = "host")]
extern crate std;

pub mod descriptor;
mod field;
#[cfg(feature = "host")]
pub mod host;
// Used by the derive's generated code and the crate's own tests; the user API
// is re-exported at the root.
#[doc(hidden)]
pub mod map;
// Rule descriptors and check bodies that the derive's generated code calls.
#[doc(hidden)]
pub mod rules;
mod stage;

/// Why a read, write or staged write was refused.
///
/// When more than one problem applies, the first in this order is returned:
/// `OutOfRange`, `AccessError`, `ValidationError`.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "defmt", derive(defmt::Format))]
#[non_exhaustive]
pub enum Error {
    /// The span `[addr, addr + len)` goes past the end of the register map.
    OutOfRange,
    /// A write or staged write touches a byte the host may not write. That is
    /// a read-only field, a skipped field, or bytes a section or table leaves
    /// unused.
    AccessError,
    /// [`StagedWrites`] has no room for the bytes or for one more entry.
    /// Nothing was staged.
    StagingFull,
    /// A rule on a field the write covers refused the new value.
    ValidationError(ValidationKind),
}

/// Which kind of rule refused a write, inside [`Error::ValidationError`].
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "defmt", derive(defmt::Format))]
pub enum ValidationKind {
    /// A `bool` field got a byte other than 0 or 1, or an [`Enum`] field got
    /// a byte that is not one of its variants. An element of a `bool` or
    /// enum array is checked the same way.
    Enum,
    /// A compare rule from `#[ct_field(...)]` failed, like `le`, `within` or
    /// `bits`.
    Compare,
}

// `bool` is `u8` 0/1; any other byte is UB on a later typed read.
// Used by the Block derive's generated code.
#[doc(hidden)]
pub const BOOL_ALLOWED: &[u8] = &[0, 1];

/// The valid values of an enum field.
///
/// The [`Enum`] derive implements this. The Block derive uses `ALLOWED` to
/// refuse any other byte in a field of this type, or in an element of an
/// array of this type, and `VARIANTS` for the field's [`FieldDesc`].
///
/// # Safety
///
/// Only the [`Enum`] derive implements it. The write checks trust `ALLOWED`:
/// it lists exactly the discriminants of `Self`, a `#[repr(u8)]` enum. A byte
/// that is not a variant, stored in an enum field, is undefined behavior when
/// firmware reads the field.
#[diagnostic::on_unimplemented(
    message = "`{Self}` does not expose an `ALLOWED` discriminant slice",
    label = "missing `#[derive(control_table::Enum)]`",
    note = "add `#[derive(Enum)]` and `#[repr(u8)]` to `{Self}` to generate `ALLOWED`"
)]
pub unsafe trait HasAllowed {
    /// The discriminant of every variant, in declaration order.
    const ALLOWED: &'static [u8];
    /// The name and discriminant of every variant, in declaration order.
    const VARIANTS: &'static [descriptor::EnumVariant];
}

// What the Block derive reads from a field type that is not a primitive: its
// starting value, the bytes a host may write (an enum), the bits a host may
// set (a flags type) and its descriptor kind. The Block derive goes through
// it for every such type, so a new kind of field type needs no new attribute.
//
// # Safety
//
// Only the `Enum` and `Flags` derives implement it. `ALLOWED` lists exactly
// the valid bytes of a one-byte type. It is `None` only when every bit
// pattern of the type is a valid value.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be a table field",
    label = "this type is not a primitive, an `Enum` type or a `Flags` type",
    note = "Add `#[derive(Enum)]` to a `#[repr(u8)]` enum, or add `#[derive(Flags)]` to the derive list inside its `bitflags!` block (feature `bitflags`)."
)]
pub unsafe trait TypeRules: Scalar {
    const INIT: Self;
    const ALLOWED: Option<&'static [u8]>;
    // The host-write mask, `None` when it covers the whole width.
    const MASK: Option<u32>;
    const KIND: descriptor::FieldKind;
}

#[cfg(feature = "bitflags")]
#[doc(hidden)]
pub mod flags;

pub use field::{Field, Scalar, SectionOf};
#[doc(hidden)]
pub use field::{FieldRepr, FieldType};
pub use stage::{STAGE_DATA_CAP, STAGE_ENTRY_CAP, Snapshot, StagedWrites};

#[cfg(feature = "bitflags")]
pub use control_table_derive::Flags;
pub use control_table_derive::{Block, Enum, Section, Table};

pub use descriptor::{EnumVariant, FieldDesc, FieldKind, FlagDesc};
#[doc(hidden)]
pub use map::View;
pub use map::{RegisterFile, RegisterMap, SectionMeta};

// The README has a `Flags` example, so its code needs the feature.
#[cfg(all(doctest, feature = "bitflags"))]
#[doc = include_str!("../../README.md")]
struct ReadmeDoctests;
