# Changelog

All notable changes to this project are written down in this file. The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project follows [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.1.0] - unreleased

The first release of `control-table` and `control-table-derive`.

### Added

- `Block`, `Section`, `Table` and `Enum` derive macros that build a register table from `#[repr(C)]` structs and `#[repr(u8)]` enums, with compile-time checks for padding, section sizes and section base addresses.
- A generated `<Table>Cell` with byte access by address and length (`RegisterFile`: `read`, `write`, `write_split`, `check_split`, `store_split`) and typed access by field (`RegionStorage`, `RegionStorageRaw`).
- Field checks in `#[ct_field(...)]`: `access = ro`, `skip`, `lt`, `le`, `gt`, `ge`, `eq`, `ne`, `bits`, `max_ones`, `within`, `abs` and `off_pair`. `bool` and `Enum` fields get a value check on their own.
- Staged writes with `StagedWrites`, `Snapshot`, `stage`, `revert_to` and `commit_staged`. The buffer size is set with `CONTROL_TABLE_STAGE_DATA_CAP` and `CONTROL_TABLE_STAGE_ENTRY_CAP`.
- Write hooks with `#[ct_field(hook = ...)]` and `dispatch_events`.
- An `addr` module with a `u16` constant per field, and `FIELDS` descriptors for host tools.
- Features `defmt`, `fn-align` (nightly) and `sync-unsafe-cell` (nightly).

[0.1.0]: https://github.com/OpenServoCore/control-table
