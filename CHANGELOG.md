# Changelog

All notable changes to this project are written down in this file. The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project follows [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.1.0] - unreleased

The first release of `control-table` and `control-table-derive`.

### Added

- `Block`, `Section`, `Table` and `Enum` derive macros that build a register table from `#[repr(C)]` structs and `#[repr(u8)]` enums, with compile-time checks for padding, section sizes and section base addresses.
- The table struct itself works as a plain table with ordinary borrows. It has `as_bytes`, and `share` for the byte methods over an exclusive borrow.
- A generated `<Table>Cell` that the main loop and interrupt handlers share without a lock. It has `new`, `from_table`, `get_mut`, `into_inner` and `as_ptr`.
- Typed access on the cell with `get` and `set` and a `Field` token per field from a generated `field` module. Each call is one atomic load or store of the whole field. A token has `addr` and `width`, both `const fn`. Array tokens have `at` and `elems`.
- `get_elems` and `set_elems` on the cell, which copy a run of an array field's elements to or from a slice with one atomic load or store per element. The run is clipped to the slice and to the array, and the count copied is returned.
- Byte access by address and length through `RegisterFile`: `read`, `span`, `write`, `write_split`, `check_split` and the `unsafe` `store_split`. The safe methods load and store each field of up to 4 bytes whole.
- A `units` module with `unit_width` and the `unsafe` `load_unit`, for code that copies table bytes with the CPU, one volatile load per naturally aligned unit. `store_split` stores with the same units, and the module docs give the rule for both.
- `check_values`, which checks the `bool` and enum bytes of an image that is not in a table, like one read back from flash.
- Field checks in `#[ct_field(...)]`: `access = ro`, `skip`, `lt`, `le`, `gt`, `ge`, `eq`, `ne`, `bits`, `max_ones`, `within`, `abs` and `off_pair`. `bool` and `Enum` fields, and each element of an array of them, get a value check on their own.
- A `Flags` derive, with the `bitflags` feature, that makes a `bitflags` type a table field. A host-writable field of the type only takes the bits the type defines, `get` and `set` take the type, and the descriptor lists the flag names as `FieldKind::Flags` with a `FlagDesc` per named flag.
- `#[ct_field(as = Type)]` on an integer field. `get` and `set` take and return `Type` and convert with `From`, and the table keeps the integer. `Field` has a third type parameter for it. It is the type the table holds, and it defaults to the field's own type.
- Staged writes with `StagedWrites`, `Snapshot`, `stage`, `stage_split`, the `unsafe` `stage_split_unchecked`, `revert_to`, `iter`, `iter_from` and `commit_staged`. A buffer carries the type of its table, and two const parameters set its size in bytes and in writes. `StagedWrites::new` is a `const fn`, so a buffer can be built in a `static` with no zeroing. `len`, `is_empty` and `snapshot` are not `const fn`. A walk with `iter` or `iter_from` has at most as many items as the buffer has writes.
- Write hooks with `#[ct_field(hook = ...)]` and `run_hooks`, on the cell and on the plain table. Only the block names its hook trait.
- An `addr` module with a `u16` constant per field, and `FIELDS` descriptors for host tools, on the table and on `RegisterMap`. A descriptor has the kind `Uint`, `Int`, `Float`, `Bool`, `Enum` or `Flags`, and an array has the kind of its element and a `count`.
- `unsafe` traits `RegisterMap`, `Scalar` and `SectionOf`, which only the derives implement.
- A `host` feature with the `control_table::host` module, for host tools. `Descriptor::of` makes an owned copy of a table's `FIELDS` and size that derives `Serialize` and `Deserialize`, `to_json` renders it as pretty JSON, and `check_file` compares a checked-in file with a fresh export. `Descriptor::parse` and `field` read a descriptor back as `FieldInfo` entries, and `decode` and `encode` turn a field's bytes into a `Value` and back by the field's kind, element by element for an array, with `CodecError` when they cannot.
- `Error` and `ValidationKind`, with `Display`, and `core::error::Error` for `Error`.
- Features `defmt`, `bitflags`, `host` and `tinyslice`. With `tinyslice` the short copies and searches use the inline forms of the `tinyslice` crate instead of the standard methods, with the same behavior.

[0.1.0]: https://github.com/OpenServoCore/control-table/releases/tag/v0.1.0
