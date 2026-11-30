# control-table

control-table is a `no_std` register table library for Rust. You lay out the table as plain `#[repr(C)]` structs, and the derive macros turn them into a flat byte map with fixed addresses. A host can then read and write that map by address and length, the way it would talk to a register file on a chip.

I built it for [OpenServoCore](https://github.com/OpenServoCore) (OSC), an open smart servo project, where it holds the servo's control table.

Every write is checked before it lands. It has to stay inside the map, touch only writable bytes and pass the rules on the fields it covers (enum and bool values, and compares against a constant or another field). Writes can also be staged and committed later in one go. The derives also give you an address constant for every field and a descriptor list (name, address, width, kind, bounds) that a host tool can export.

## Example

```rust
use control_table::{Block, Enum, Error, RegisterFile, Table, ValidationKind};

#[repr(u8)]
#[derive(Copy, Clone, PartialEq, Debug, Enum)]
pub enum Mode {
    Idle = 0,
    Run = 1,
}

#[repr(C)]
#[derive(Block)]
pub struct Limits {
    #[ct_field(access = ro)]
    pub model: u16,
    #[ct_field(le = 100u8)]
    pub max_ratio: u8,
    pub mode: Mode,
}

// The Table derive finds each section's addresses in a module named after its field.
mod config {
    use super::Limits;
    use control_table::Section;

    #[repr(C)]
    #[derive(Section)]
    #[ct_section(base = 0x0000, size = 4)]
    pub struct Config {
        pub limits: Limits,
    }
}

#[repr(C)]
#[derive(Table)]
#[ct_table(size = 4)]
pub struct Regs {
    pub config: config::Config,
}

fn main() {
    let regs = RegsCell::new();
    let a = addr::config::limits::MAX_RATIO;

    regs.write(a, &[80]).unwrap();
    assert_eq!(regs.read(a, 1).unwrap(), &[80]);
    let too_big = regs.write(a, &[200]);
    assert_eq!(too_big, Err(Error::ValidationError(ValidationKind::Compare)));
    let read_only = regs.write(addr::config::limits::MODEL, &[1, 0]);
    assert_eq!(read_only, Err(Error::AccessError));
}
```

The derives check the layout at compile time. A section size that does not match, padding between fields, or a section base that is not its offset in the table fails the build. The `tests/ui` folder has these cases and a few more.

## Features

- `defmt` derives `defmt::Format` for the error types.
- `fn-align` (nightly) pins the hot read and write paths to 4-byte function alignment. It is for chips where the time to fetch a function depends on where it starts.
- `sync-unsafe-cell` (nightly) implements the region storage traits for `core::cell::SyncUnsafeCell`.

No feature is on by default.

The staging buffer sizes are set at build time with the `CONTROL_TABLE_STAGE_DATA_CAP` and `CONTROL_TABLE_STAGE_ENTRY_CAP` environment variables (256 bytes and 16 entries by default).

## Status

This is pre-1.0 and the API will still move. It builds on stable Rust; only the two features marked nightly need a nightly compiler. The compile-error fixtures in `tests/ui` are checked against nightly's wording, so run them there.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT) at your option.
