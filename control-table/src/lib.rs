//! A `no_std` register table, derived from plain `#[repr(C)]` structs.
//!
//! A register table (I call it a control table) is a block of memory in a
//! device that a host reads and writes by address and length. Each address
//! holds a typed field. Some fields are read-only, some only take certain
//! values, and some writes should wait and be applied together later. This
//! crate gives you that table from a few structs and four derive macros. Your
//! firmware code uses the fields by name, and the host uses the same bytes by
//! address.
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
//!   size, so you can leave room to grow.
//! - A **table** is a `#[repr(C)]` struct of sections with `#[derive(Table)]`.
//!   The sections follow each other in the table, and each section's base
//!   address is its byte offset in the table.
//!
//! The **register map** is the table seen as a flat run of bytes, from address
//! 0 to the table size. The host only sees the register map.
//!
//! For a table struct `Regs`, the derives generate:
//!
//! - `RegsCell`, which holds a `Regs` and is what you put in a `static`. It
//!   implements [`RegisterMap`], so it has the byte methods of
//!   [`RegisterFile`] (`read`, `write`, `stage`, `commit_staged`). It also
//!   implements [`RegionStorage`] for typed access from firmware code.
//! - An `addr` module next to the table, with one `u16` constant per field,
//!   for example `addr::config::limits::MAX_RATIO`.
//! - `Regs::FIELDS`, a list of [`FieldDesc`] (name, address, width, kind,
//!   bounds) that a host tool can export.
//! - `const fn new()` on every block, section and table, and on the cell.
//!
//! [`Enum`] derives the list of valid values for a `#[repr(u8)]` enum, so an
//! enum field refuses any other byte.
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
//! // The Table derive looks for each section's `addr` module in a module
//! // named after the table field, so each section goes in its own module.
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
//!     assert_eq!(REGS.read(a, 1).unwrap(), &[80]);
//!
//!     let too_big = REGS.write(a, &[200]);
//!     assert_eq!(too_big, Err(Error::ValidationError(ValidationKind::Compare)));
//!
//!     let read_only = REGS.write(addr::config::limits::MODEL, &[1, 0]);
//!     assert_eq!(read_only, Err(Error::AccessError));
//! }
//! ```
//!
//! The generated code names this crate as `::control_table`, so depend on it
//! under that name and do not rename it in `Cargo.toml`. You do not need to
//! depend on `control-table-derive` yourself.
//!
//! # Laying out a table
//!
//! - Put `#[repr(C)]` on every block, section and table, and `#[repr(u8)]` on
//!   every enum.
//! - Leave no padding. Order the fields so each one is naturally aligned, or
//!   fill the gaps with reserved fields like `_rsvd: [u8; 3]` marked
//!   `#[ct_field(skip)]`. The derives refuse padding because the host can read
//!   every byte, and padding bytes are not initialized.
//! - Give a section a `size` larger than its blocks if you want room to grow,
//!   and fill the rest with a `#[ct_section(skip)]` tail array. The table
//!   works the same way with `#[ct_table(skip)]`.
//! - Put each section struct in its own module, named after the table field
//!   that holds it, next to the table. The Table derive re-exports
//!   `<field>::addr` from there.
//! - In a section's module, bring each block type into scope by its bare name
//!   (`use super::Limits;`).
//! - Give every block struct a name that is unique in your crate. Each block
//!   defines a hidden `#[macro_export]` macro named after the crate and the
//!   block, and two blocks with the same name clash.
//! - Addresses are `u16`, so a table holds at most 65535 bytes.
//!
//! A block field can be an integer (`u8` to `u128`, `i8` to `i128`, `usize`,
//! `isize`), `f32`, `f64`, `bool`, an [`Enum`] type, or an array of those. I
//! would stay with fixed-width types, since `usize` changes the layout from
//! one target to another.
//!
//! # Reading and writing bytes
//!
//! [`RegisterFile`] gives the cell a memory-like interface for the host side.
//! [`read`](RegisterFile::read) returns the bytes at an address.
//! [`write`](RegisterFile::write) checks the bytes, then stores them. A write
//! is refused, and the table is left untouched, in these cases, checked in
//! this order:
//!
//! 1. The span goes past the end of the map ([`Error::OutOfRange`]).
//! 2. The span touches a byte that is not writable, like a read-only field, a
//!    skipped field or a reserved tail ([`Error::AccessError`]).
//! 3. A rule on a field that the span covers fails
//!    ([`Error::ValidationError`]). Enum and `bool` rules run first, then the
//!    compare rules, each in address order. The first failure is returned.
//!
//! A write can start or end in the middle of a field. The rules then check the
//! whole field, with the new bytes on top of the bytes already there.
//!
//! The rules run only for the fields a write covers. A rule like
//! `target <= max_ratio` is checked when `target` is written. Writing a lower
//! `max_ratio` later does not check `target` again.
//!
//! The `_split` methods ([`write_split`](RegisterFile::write_split),
//! [`stage_split`](RegisterFile::stage_split)) take the source bytes in two
//! pieces, `head` then `tail`. You get the bytes in two pieces when a message
//! read out of a ring buffer wraps around the end.
//! [`check_split`](RegisterFile::check_split) and
//! [`store_split`](RegisterFile::store_split) are the two halves of
//! `write_split`, for when you need to do something between the check and the
//! store.
//!
//! # Typed access from firmware
//!
//! The firmware side reads and writes fields by name, through
//! [`RegionStorage`]. [`with`](RegionStorage::with) gives a `&Regs` to a
//! closure, and [`with_mut`](RegionStorage::with_mut) gives a `&mut Regs`.
//! These do not run the access checks or the rules. The compare rules are for
//! the host, and Rust's types already keep a `bool` or enum field valid.
//! [`RegionStorageRaw`] gives a raw pointer to the table, for DMA
//! or for volatile access to one field.
//!
//! ```
//! # use control_table::{Block, RegionStorage, RegisterFile, Table};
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
//! let regs = RegsCell::new();
//!
//! // The firmware sets a read-only field. The host cannot write it.
//! regs.with_mut(|t| t.config.limits.model = 0x0102);
//! assert_eq!(regs.read(addr::config::limits::MODEL, 2).unwrap(), &[0x02, 0x01]);
//!
//! regs.write(addr::config::limits::MAX_RATIO, &[42]).unwrap();
//! assert_eq!(regs.with(|t| t.config.limits.max_ratio), 42);
//! # }
//! ```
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
//! [`StagedWrites::revert_to`] drops everything staged after it. That is how
//! you back out of a message that fails halfway through.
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
//! assert_eq!(regs.read(MAX_RATIO, 1).unwrap(), &[0]); // not stored yet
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
//! assert_eq!(regs.read(MAX_RATIO, 2).unwrap(), &[50, 0]);
//! assert!(staged.is_empty());
//! # }
//! ```
//!
//! Each staged write is checked against the table as it is when you stage it.
//! It does not see writes staged before it, and `commit_staged` does not check
//! again. So two staged writes that each pass a cross-field rule alone can
//! still break it together.
//!
//! The buffer has a fixed size (see [Build-time settings](#build-time-settings)).
//! When it is full, `stage` returns [`Error::StagingFull`] and stages nothing.
//!
//! # Write hooks
//!
//! A hook is a method on your own trait that gets the new value of a field
//! after a write. Tag the field with `#[ct_field(hook = method)]` and name the
//! trait with `#[ct_block(hooks = Trait)]`. Add `hooks = Trait` to the section
//! and the table that hold the block too.
//!
//! The derives do not call hooks on their own. After a write or a commit, call
//! `dispatch_events(addr, len, &mut hooks)` on the table with the span you
//! wrote. Every hooked field that overlaps the span gets its method called
//! with the field's value. The `hooks` example in the repository has the full
//! setup, and the [`Block`] derive docs have the attribute details.
//!
//! ```
//! # use control_table::{Block, RegionStorage, RegisterFile, Table};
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
//! regs.with(|t| t.dispatch_events(a, 1, &mut seen));
//! assert_eq!(seen.0, Some(3));
//! # }
//! ```
//!
//! # Descriptors for a host tool
//!
//! `Regs::FIELDS` is a `const` array of [`FieldDesc`], one per field that is
//! not skipped, in address order. It has each field's name, table address,
//! width, whether the host can write it, its [`FieldKind`] (with the variant
//! names of an enum) and the `min` and `max` from its compare rules. A host
//! tool can walk it to print a register list or generate a client.
//!
//! A `const` is only placed in the binary where code uses it. If the firmware
//! never reads `FIELDS`, the descriptors take no flash.
//!
//! # Concurrency and safety
//!
//! The cell holds the table in an `UnsafeCell` and is `Sync`, so you can put
//! it in a `static` and use it from `main` and from interrupt handlers. The
//! crate takes no lock. It relies on you to keep these rules:
//!
//! - **One writer at a time.** At most one context writes to a cell at any
//!   time. A write is a call to `write`, `write_split`, `store_split`,
//!   `commit_staged` or [`with_mut`](RegionStorage::with_mut), or a store
//!   through [`region_ptr`](RegionStorageRaw::region_ptr). If more than one
//!   context writes, put each write inside a critical section.
//! - **No borrow across a write.** Do not hold the slice from `read`, or the
//!   reference from `with`, `with_mut` or the cell's `table()`, while a write
//!   can run in another context. Copy out what you need first.
//! - **No nesting.** Do not call `with`, `with_mut` or a write method on a
//!   cell from inside a `with_mut` closure on the same cell. That makes a
//!   second reference to the table while the `&mut` is alive.
//! - **Only checked bytes.** `store_split`, and
//!   [`StagedWrites::push`] followed by `commit_staged`, store bytes without
//!   the access check or the rules. Pass them only bytes that passed
//!   `check_split` or `stage` on the same table. Otherwise a `bool` or enum
//!   field can end up holding a byte that is not one of its values.
//!
//! All of these calls are safe Rust, and the crate does not catch a broken
//! rule. Breaking one is still undefined behavior.
//!
//! When the rules hold, this is what a reader sees. The byte write path
//! (`write`, `store_split`, `commit_staged`) stores each naturally aligned
//! unit of 1, 2 or 4 bytes with one volatile store. So a reader that
//! interrupts a write sees each field of up to 4 bytes either all old or all
//! new. Two fields can still disagree, for example when the write happens
//! between the reader's two loads. A field wider than 4 bytes, like a `u64` or
//! an array, can be seen half written. Writes through `with_mut` are plain
//! Rust stores, and the compiler picks their width.
//!
//! The stores are volatile but not atomic, and there are no fences. On a chip
//! with more than one core, add your own synchronization around the cell.
//!
//! # Features
//!
//! - `defmt` derives `defmt::Format` for [`Error`] and [`ValidationKind`].
//! - `fn-align` (nightly) aligns the hot read and write functions to 4 bytes.
//!   It is for chips where the time to fetch a function depends on where it
//!   starts.
//! - `sync-unsafe-cell` (nightly) implements [`RegionStorage`] and
//!   [`RegionStorageRaw`] for `core::cell::SyncUnsafeCell<Regs>`.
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
//!   write you stage.
//! - `CONTROL_TABLE_STAGE_ENTRY_CAP` is the number of staged writes
//!   ([`STAGE_ENTRY_CAP`], 16 by default).
//!
//! The values are decimal integers. Set them in `.cargo/config.toml` of the
//! project you build:
//!
//! ```toml
//! [env]
//! CONTROL_TABLE_STAGE_DATA_CAP = "512"
//! CONTROL_TABLE_STAGE_ENTRY_CAP = "32"
//! ```
//!
//! There is one value per build, shared by every table in it. Keep the data
//! cap at 65535 or below, since the buffer stores offsets as `u16`.
//!
//! # Toolchain
//!
//! The crate builds on stable Rust, edition 2024. The minimum version is in
//! `rust-version` in `Cargo.toml`. Only the `fn-align` and
//! `sync-unsafe-cell` features need nightly.

#![no_std]
#![cfg_attr(feature = "fn-align", feature(fn_align))]
#![cfg_attr(feature = "sync-unsafe-cell", feature(sync_unsafe_cell))]

pub mod descriptor;
// Used by the derive's generated code and the crate's own tests; the user API
// is re-exported at the root.
#[doc(hidden)]
pub mod map;
mod region;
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
    /// a byte that is not one of its variants.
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
/// refuse any other byte in a field of this type, and `VARIANTS` for the
/// field's [`FieldDesc`].
///
/// Do not implement it by hand. The write checks trust `ALLOWED`. A byte that
/// is not a variant of the enum, stored in an enum field, is undefined
/// behavior when firmware reads the field.
#[diagnostic::on_unimplemented(
    message = "`{Self}` does not expose an `ALLOWED` discriminant slice",
    label = "missing `#[derive(control_table::Enum)]`",
    note = "add `#[derive(Enum)]` and `#[repr(u8)]` to `{Self}` to generate `ALLOWED`"
)]
pub trait HasAllowed {
    /// The discriminant of every variant, in declaration order.
    const ALLOWED: &'static [u8];
    /// The name and discriminant of every variant, in declaration order.
    const VARIANTS: &'static [descriptor::EnumVariant];
}

pub use region::{Region, RegionStorage, RegionStorageRaw};
pub use stage::{STAGE_DATA_CAP, STAGE_ENTRY_CAP, Snapshot, StagedWrites};

pub use control_table_derive::{Block, Enum, Section, Table};

pub use descriptor::{EnumVariant, FieldDesc, FieldKind};
#[doc(hidden)]
pub use map::View;
pub use map::{RegisterFile, RegisterMap, SectionMeta};

#[cfg(doctest)]
#[doc = include_str!("../../README.md")]
struct ReadmeDoctests;
