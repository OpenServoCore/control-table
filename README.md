# control-table

control-table is a `no_std` register table library for Rust. A table is laid out as plain `#[repr(C)]` structs, and derive macros turn them into a flat byte map with fixed addresses. A host reads and writes that map by address and length, the way it would talk to a register file on a chip. The firmware reads and sets the same fields by name.

It was built for [OpenServoCore](https://github.com/OpenServoCore), an open smart servo project, where it holds the servo's control table. There the control loop, the interrupt handlers and the bus protocol all use one table on a small chip. Therefore no call takes a lock, masks interrupts or waits, and reading or setting a field is one load or one store.

What it has:

- A layout that is checked when the firmware is built. Padding, a wrong section size or a wrong base address fails the build.
- A shared cell that goes in a `static`. The main loop and interrupt handlers use it without a lock.
- Checks on every host write. A write is refused if it goes past the end of the map, touches a read-only byte, or breaks a rule on a field it covers.
- Staged writes, which are checked when they arrive and stored later together.
- Write hooks, which tell the firmware which fields a write changed.
- Flag sets and packed bit fields as typed fields.
- A descriptor of every field, with a JSON export and a value codec for host tools.

Safe code cannot break the table's memory safety. In the few places where Rust's types cannot express a fast path that firmware needs, the path is `unsafe` and its rule is written down.

## Getting started

The crate is not on crates.io yet, so add it as a git dependency:

```toml
[dependencies]
control-table = { git = "https://github.com/OpenServoCore/control-table" }
```

The derive macros come with it. `control-table-derive` needs no entry of its own.

It builds on stable Rust 1.92 or newer, for any target with 32-bit atomic load and store.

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

// Each section goes in a module named after its field in the table.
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
    // The host writes bytes by address.
    let a = addr::config::limits::MAX_RATIO;
    REGS.write(a, &[80]).unwrap();

    let too_big = REGS.write(a, &[200]);
    assert_eq!(too_big, Err(Error::Validation(ValidationKind::Compare)));

    let not_a_mode = REGS.write(addr::config::limits::MODE, &[7]);
    assert_eq!(not_a_mode, Err(Error::Validation(ValidationKind::Enum)));

    let read_only = REGS.write(addr::config::limits::MODEL, &[1, 0]);
    assert_eq!(read_only, Err(Error::Access));

    // The firmware reads and sets fields by name.
    assert_eq!(REGS.get(field::config::limits::MAX_RATIO), 80);
    REGS.set(field::config::limits::MODE, Mode::Run);
}
```

The `control-table/examples` folder has five programs that run on a desktop computer:

| Example | What it shows | Run it with |
|---------|---------------|-------------|
| `basic` | A table on a shared cell, checked host writes, typed access and a staged write. | `cargo run --example basic` |
| `staged` | Staged writes, backing a message out with a snapshot, and a commit. | `cargo run --example staged` |
| `hooks` | Write hooks that give the firmware the fields a write changed. | `cargo run --example hooks` |
| `flags` | A `bitflags` type and a packed bit field as table fields. | `cargo run --example flags --features bitflags` |
| `export` | The descriptor export to JSON and the value codec on the host side. | `cargo run --example export --features host` |

## Concepts

The guide is in [`control-table/docs`](control-table/docs), one file per topic. `cargo doc -p control-table --open` shows the same text as one page with links to every item. In the guide's code, a line that starts with `#` is setup that the built docs hide.

| Topic | What it covers |
|-------|----------------|
| [The model](control-table/docs/overview.md) | Fields, blocks, sections and tables, and what the derives generate. |
| [Laying out a table](control-table/docs/layout.md) | Padding, reserved bytes, room to grow, and where each struct goes. |
| [Two ways to hold a table](control-table/docs/holding.md) | The plain struct with ordinary borrows, and the shared cell for a `static`. |
| [Reading and setting a field](control-table/docs/fields.md) | `get`, `set`, runs of array elements and field tokens on the firmware side. |
| [Reading and writing bytes](control-table/docs/bytes.md) | `read`, `write` and the checks a host write passes. |
| [Staged writes](control-table/docs/staging.md) | Checking writes when they arrive and storing them later, with snapshots. |
| [Write hooks](control-table/docs/hooks.md) | Calling firmware code for the fields a write changed. |
| [Flags and bit fields](control-table/docs/flags.md) | `bitflags` types as fields, and packed integers with `as`. |
| [Descriptors and the host side](control-table/docs/host.md) | The field list, the JSON export and the value codec. |
| [Design choices](control-table/docs/design.md) | What a reader sees while a writer runs, what the types refuse, and every rule of the `unsafe` fast paths. |

Each derive macro has a reference page with all of its attributes, what it generates and its compile errors:

- [`Block`](control-table-derive/docs/block.md), with the field rules of `#[ct_field(...)]` like `access = ro`, `le`, `within` and `bits`
- [`Section`](control-table-derive/docs/section.md)
- [`Table`](control-table-derive/docs/table.md)
- [`Enum`](control-table-derive/docs/enum.md)
- [`Flags`](control-table-derive/docs/flags.md)

## Feature flags

No feature is on by default.

| Feature | What it adds | Needs |
|---------|--------------|-------|
| `defmt` | `defmt::Format` for `Error` and `ValidationKind`, so the firmware can log them. | The `defmt` crate. |
| `bitflags` | The `Flags` derive, which makes a `bitflags` type a table field. The host can only set the bits the type defines. | `bitflags` 2 in the project's own `Cargo.toml`. |
| `host` | The `control_table::host` module, which exports descriptors to JSON, reads them back and turns field bytes into values and back. It is for host tools, and the firmware build leaves it off. | `std`. It brings in `serde` and `serde_json`. |
| `tinyslice` | The inline forms of the `tinyslice` crate for the short copies and searches, like the copy into a staging buffer and the byte search of the `bool` and enum checks, in place of the standard methods. The behavior is the same. | The `tinyslice` crate. |

## Status

The crate is pre-1.0 and its API can still change. [CHANGELOG.md](CHANGELOG.md) lists what each release has.

## Contributing

Bug reports and pull requests are welcome on [GitHub](https://github.com/OpenServoCore/control-table). CI runs these on every pull request, and they can be run locally first:

```sh
cargo fmt --all --check
cargo clippy --workspace --tests --features control-table/bitflags,control-table/host -- -D warnings
cargo test --workspace --features control-table/bitflags
cargo test --workspace --features control-table/bitflags,control-table/host -- --skip compile_fail
```

- The tests in `tests/ui`, `tests/ui_safe` and `tests/ui_flags` check compile errors and quote the compiler's wording. They need the `rust-src` component and the current stable release. They run with the `bitflags` feature alone, because the wording of one error depends on the feature set, so the run with `host` skips them. When a new release rewords an error, `TRYBUILD=overwrite cargo test --workspace --features control-table/bitflags` writes them again.
- A change to the shared cell or to an `unsafe` block is also run under Miri: `cargo +nightly miri test -p control-table --features bitflags --lib --test shared_cell --test checked_writes --test flags_field --test as_field`.
- Docs are written in the third person and the present tense.
- A commit subject is `area: lowercase imperative`, like `derive: refuse usize fields`.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT) at your option.

Unless stated otherwise, any contribution submitted for inclusion in this work is licensed as above, without any additional terms or conditions.
