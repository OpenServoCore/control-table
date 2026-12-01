# Features

- `defmt` derives `defmt::Format` for [`Error`] and [`ValidationKind`].
- `bitflags` adds the `Flags` derive, which makes a `bitflags` type a table field (see [Flag sets](#flag-sets)).
- `host` adds the `host` module, which exports descriptors to JSON, reads them back and codes field values (see [The host side](#the-host-side)). It needs `std`.
- `fn-align` (nightly) aligns the hot read and write functions to 4 bytes. It is for chips where the time to fetch a function depends on where it starts.

No feature is on by default.

# Toolchain

The crate builds on stable Rust, edition 2024. The minimum version is in `rust-version` in `Cargo.toml`. Only the `fn-align` feature needs nightly. The target needs 32-bit atomic load and store (see [Limits](#limits)).
