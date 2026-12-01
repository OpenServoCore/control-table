# Features

- `defmt` derives `defmt::Format` for [`Error`] and [`ValidationKind`].
- `bitflags` adds the `Flags` derive, which makes a `bitflags` type a table field (see "Flag sets").
- `host` adds the `host` module, which exports descriptors to JSON, reads them back and codes field values (see "The host side"). It needs `std`.
- `tinyslice` makes the short copies and searches, like the copy into a staging buffer and the byte search of the `bool` and enum checks, use the inline forms of the `tinyslice` crate. A copy of 0 to 3 bytes then makes no call, and the byte search does not link the word-at-a-time search of `core`. With it off they use the standard methods. The behavior is the same either way.

No feature is on by default.

# Toolchain

The crate builds on stable Rust, edition 2024. The minimum version is in `rust-version` in `Cargo.toml`. No feature needs nightly. The target needs 32-bit atomic load and store (see "Limits").
