A `no_std` register table, derived from plain `#[repr(C)]` structs.

A register table is a block of memory in a device that a host reads and writes by address and length. This crate also calls it a control table. Each address holds a typed field. Some fields are read-only, some only take certain values, and some writes should wait and be applied together later. This crate builds that table from a few structs and four derive macros. The firmware code reads and sets the fields by name, and the host uses the same bytes by address.

It is built for small chips that run a fast control loop, where the main loop and the interrupt handlers all use the same table. No call takes a lock, and reading or setting a field is one load or one store. The [Design choices](#design-choices) section at the end has the full contract.

# The model

There are four layers, from small to big.

- A **field** is one named value with a fixed address, like a `u16` or a `bool`. It can be read-only, and it can carry rules that a write must pass.
- A **block** is a `#[repr(C)]` struct of fields with `#[derive(Block)]`. It groups the fields that belong together.
- A **section** is a `#[repr(C)]` struct of blocks with `#[derive(Section)]`. It sits at a fixed base address and has a fixed size, so it can leave room to grow.
- A **table** is a `#[repr(C)]` struct of sections with `#[derive(Table)]`. The sections follow each other in the table, and each section's base address is its byte offset in the table.

The **register map** is the table seen as a flat run of bytes, from address 0 to the table size. The host only sees the register map.

For a table struct `Regs`, the derives generate:

- `Regs` itself, which stays a plain struct. It can be owned, borrowed and changed like any other struct. The derive adds `as_bytes`, `share` and `run_hooks` to it.
- `RegsCell`, which holds a `Regs` that several contexts share, for example in a `static`. Every method on it takes `&self`. It has `get` and `set` for typed access from firmware code, and it implements [`RegisterMap`], so it has the byte methods of [`RegisterFile`] (`read`, `write`, `stage`, `commit_staged` and the rest) for the host side.
- An `addr` module next to the table, with one `u16` constant per field, for example `addr::config::limits::MAX_RATIO`.
- A `field` module next to the table, with one [`Field`] token per field, for example `field::config::limits::MAX_RATIO`. A token is what `get` and `set` take.
- `Regs::FIELDS`, a list of [`FieldDesc`] (name, address, width, kind, bounds) that a host tool can export.
- `const fn new()` on every block, section and table, and on the cell.

[`Enum`] derives the list of valid values for a `#[repr(u8)]` enum, so an enum field refuses any other byte. With the `bitflags` feature, `Flags` makes a `bitflags` type a field, and the host can only set the bits the type defines. [Flags and bit fields](#flags-and-bit-fields) has the details.

The derives check the layout at compile time. A struct with padding, a section whose size does not match its `size`, or a section whose `base` is not its offset in the table fails the build. Each derive's docs list its attributes and its errors.

# Quick start

```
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

// The Table derive looks for each section's `addr` and `field` modules in
// a module named after the table field, so each section goes in its own
// module.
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

static REGS: RegsCell = RegsCell::new();

fn main() {
    let a = addr::config::limits::MAX_RATIO;

    REGS.write(a, &[80]).unwrap();
    assert_eq!(REGS.get(field::config::limits::MAX_RATIO), 80);

    let too_big = REGS.write(a, &[200]);
    assert_eq!(too_big, Err(Error::Validation(ValidationKind::Compare)));

    let read_only = REGS.write(addr::config::limits::MODEL, &[1, 0]);
    assert_eq!(read_only, Err(Error::Access));
}
```

The generated code names this crate as `::control_table`, so a project depends on it under that name and does not rename it in `Cargo.toml`. `control-table-derive` needs no dependency entry of its own.
