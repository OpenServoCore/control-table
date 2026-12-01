# control-table

control-table is a `no_std` register table library for Rust. A table is laid out as plain `#[repr(C)]` structs, and the derive macros turn them into a flat byte map with fixed addresses. A host can then read and write that map by address and length, the way it would talk to a register file on a chip. The firmware reads and sets the same fields by name.

It was built for [OpenServoCore](https://github.com/OpenServoCore) (OSC), an open smart servo project, where it holds the servo's control table.

There are two ways to hold a table. The plain struct works with ordinary borrows, for when one context owns the table or the caller guards it with its own lock. The generated cell goes in a `static`, and the main loop and interrupt handlers share it without a lock. On the cell, the firmware reads and sets a field with `get` and `set` and a token from the generated `field` module.

A host write is refused if it goes past the end of the map, touches a read-only byte, or breaks a rule on a field it covers. Writes can also be staged and committed later in one go. The derives also give an address constant for every field and a descriptor list (name, address, width, kind, bounds) that a host tool can export.

## Adding it to a project

It is not on crates.io yet, so add it as a git dependency:

```toml
[dependencies]
control-table = { git = "https://github.com/OpenServoCore/control-table" }
```

The derive macros come with it. `control-table-derive` needs no entry of its own in `Cargo.toml`.

## Example

```rust
use control_table::{Block, Enum, Error, RegisterFile, StagedWrites, Table, ValidationKind};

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

// The Table derive finds each section's `addr` and `field` modules in a module named after its field.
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
    let f = field::config::limits::MAX_RATIO;

    regs.write(a, &[80]).unwrap();
    assert_eq!(regs.get(f), 80);
    let too_big = regs.write(a, &[200]);
    assert_eq!(too_big, Err(Error::Validation(ValidationKind::Compare)));
    let read_only = regs.write(addr::config::limits::MODEL, &[1, 0]);
    assert_eq!(read_only, Err(Error::Access));

    // Staged writes are checked now and stored later, together.
    let mut staged = StagedWrites::<RegsCell>::new();
    regs.stage(a, &[60], &mut staged).unwrap();
    regs.stage(addr::config::limits::MODE, &[Mode::Run as u8], &mut staged).unwrap();
    assert_eq!(regs.get(f), 80);
    regs.commit_staged(&mut staged);
    let mut bytes = [0u8; 2];
    regs.read(a, &mut bytes).unwrap();
    assert_eq!(bytes, [60, 1]);
    assert_eq!(regs.get(field::config::limits::MODE), Mode::Run);
}
```

The derives check the layout at compile time. A section size that does not match, padding between fields, or a section base that is not its offset in the table fails the build. The `tests/ui` folder has these cases and a few more.

## Checks a field can carry

These go in `#[ct_field(...)]` on a block field:

- `access = ro` makes the field read-only for the host.
- `lt`, `le`, `gt`, `ge`, `eq` and `ne` compare the new value with a constant, or with another field, given as `&` and that field's address constant. That other field must have the same width, or the build fails.
- `within = (lo, hi)` keeps the value between two bounds.
- `bits = mask` allows only the bits in the mask, and `max_ones = n` limits how many bits are set.
- `abs` compares absolute values. `off_pair` lets a pair of limits both be 0 to mean off.

A `bool` field only takes 0 or 1, and a field of a `#[derive(Enum)]` type only takes its variants. These two checks need no attribute. An array of `bool` or of an enum is checked element by element. A set of flags is best held in a `Flags` type (see the next section) or in one integer field with `bits`, rather than in an array of `bool`.

The host's writes run these checks. The firmware's own `set` and `set_bytes` do not, so the firmware can set a read-only field or a value past a bound.

## Flags and bit fields

With the `bitflags` feature on, a type from the [bitflags](https://crates.io/crates/bitflags) crate can be a field. Declare a struct that holds one integer, derive `Flags` on it, and give it its flags with `bitflags! { impl ... }`:

```rust
use bitflags::bitflags;
use control_table::{Block, Flags};

#[derive(Copy, Clone, PartialEq, Eq, Debug, Flags)]
pub struct Fault(u8);

bitflags! {
    impl Fault: u8 {
        const OVER_CURRENT = 1 << 0;
        const OVER_TEMP = 1 << 1;
        const STALL = 1 << 2;
    }
}

#[repr(C)]
#[derive(Block)]
pub struct Status {
    // Set by the firmware. A host tool gets the flag names from the descriptor.
    #[ct_field(access = ro)]
    pub fault: Fault,
    // A host write that sets bit 3 or above is refused.
    pub fault_mask: Fault,
}
```

`get` returns a `Fault` and `set` takes one, with one load or one store. A writable field refuses any bit the type does not define, and a read-only one has no rule at all.

For a few small values packed into one integer, keep the field the integer and write `#[ct_field(as = Gains)]` on it. `get` and `set` then take and return `Gains`, converted with `From`, and the table, the rules and the host still see the integer. A type from `bitfield-struct` works as it is. The `flags` example has both.

## The host side

With the `host` feature, the `control_table::host` module writes a table's descriptors to a JSON file and reads the file back in a host tool. It needs `std`, so the firmware build leaves it off. The export is a few lines in the crate that defines the table, for example in a test or a small `bin` target:

```rust,ignore
use control_table::host::{self, Descriptor};

let json = host::to_json(&Descriptor::of::<RegsCell>())?;
std::fs::write("regs.json", json)?;
```

There is no command line tool for this. The field list is a constant of the table type, so the program that exports it has to be built together with the table.

The host tool reads the file with `Descriptor::parse`, finds a field by name with `field`, and turns bytes into values and back with `decode` and `encode`. An array field is described by the kind of one element and a count, and its value is a list. `host::check_file` compares a checked-in file with a fresh export, for a test that fails when the file is out of date. The descriptor types derive `Serialize` and `Deserialize`, so another serde format works too, and the field list can go in a larger struct with extra keys like a model name.

## Design choices

control-table is built for small chips that run a fast control loop. Therefore no call takes a lock, masks interrupts or waits, and reading or setting a field compiles to one load or one store.

The shared cell moves each field of 1, 2 or 4 bytes with one atomic load or store of the field's own width. So a reader that interrupts a writer, like a bus handler that interrupts the control loop, sees each such field either all old or all new. Two fields can come from different moments, and a field wider than 4 bytes can be seen half written.

Safe code cannot do any of these, because each one could break memory safety:

- hold a reference into the shared table
- keep the bytes from `read` across a write
- put a byte that is not one of its values into a `bool` or enum field, array elements included
- commit staged writes to another table, or use a field token on another table
- describe a layout by hand

A compare against another field of a different width fails the build.

In a few places Rust's types cannot express a fast path that firmware needs. There the crate keeps the fast path, marks it `unsafe` and documents the rule the caller has to follow. These are `store_split`, `stage_split_unchecked`, access through the cell's `as_ptr`, reading a `span`, and the traits and functions that only the derives use.

These are the rules a caller meets first:

- `store_split` takes only bytes that passed `check_split` at the same address on the same table type and have not changed since. The caller uses it only where no typed access of another width can overlap its stores, which holds on a single-core chip.
- When two contexts store the same field, the last store wins. `get` followed by `set` is two steps, so a store from another context between them is lost.
- A compare rule like `target <= max` is checked only when `target` is written. Writing a lower `max` later does not check `target` again.
- A typed `set` runs no host rule.
- The shared cell needs 32-bit atomic load and store on the target.

The crate docs list every rule, under "Design choices".

## Docs

Run `cargo doc -p control-table --open`. The crate docs explain the model, the plain table and the shared cell, field tokens, flags and bit fields, staged writes with snapshots, write hooks, descriptors, the host side, and every rule for using a table from an interrupt handler. Each derive macro's docs list all of its attributes, what it generates and its errors. The text of both is in `control-table/docs` and `control-table-derive/docs`.

The `control-table/examples` folder has five programs that run on a desktop computer:

```sh
cargo run --example basic
cargo run --example staged
cargo run --example hooks
cargo run --example flags --features bitflags
cargo run --example export --features host
```

## Features

- `defmt` derives `defmt::Format` for the error types.
- `bitflags` adds the `Flags` derive, which makes a `bitflags` type a table field.
- `host` adds the `control_table::host` module, which exports descriptors to JSON, reads them back and codes field values. It needs `std` and brings in `serde` and `serde_json`.
- `fn-align` (nightly) pins the hot read and write paths to 4-byte function alignment. It is for chips where the time to fetch a function depends on where it starts.

No feature is on by default.

## Status

This is pre-1.0 and the API will still move. It builds on stable Rust 1.92 or newer, for any target with 32-bit atomic load and store. Only the `fn-align` feature needs a nightly compiler. The compile-error fixtures in `tests/ui`, `tests/ui_safe` and `tests/ui_flags` quote the compiler's wording, so they are kept in step with the current stable release. Run them with `cargo test --features bitflags`, with the `rust-src` component installed. When a new release rewords an error, `TRYBUILD=overwrite cargo test --features bitflags` writes the fixtures again.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT) at your option.
