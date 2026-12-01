Makes a `#[repr(u8)]` enum a table field.

A block field of this type only takes a byte that is one of the variants. Any other byte is refused with `ValidationKind::Enum`. The field starts at the `#[default]` variant, or at the first variant when none is marked.

```rust
use control_table::{Block, Enum, Error, FieldKind, RegisterFile, Table, ValidationKind};

#[repr(u8)]
#[derive(Copy, Clone, PartialEq, Debug, Default, Enum)]
pub enum Mode {
    Off = 0,
    #[default]
    Hold = 2,
    Run = 5,
}

#[repr(C)]
#[derive(Block)]
pub struct Drive {
    pub mode: Mode,
}

mod control {
    use super::Drive;
    use control_table::Section;

    #[repr(C)]
    #[derive(Section)]
    #[ct_section(base = 0, size = 1)]
    pub struct Control {
        pub drive: Drive,
    }
}

#[repr(C)]
#[derive(Table)]
#[ct_table(size = 1)]
pub struct Regs {
    pub control: control::Control,
}

fn main() {
    let regs = RegsCell::new();
    let mode = field::control::drive::MODE;
    assert_eq!(regs.get(mode), Mode::Hold);

    regs.write(mode.addr(), &[5]).unwrap();
    assert_eq!(regs.get(mode), Mode::Run);
    let refused = regs.write(mode.addr(), &[1]);
    assert_eq!(refused, Err(Error::Validation(ValidationKind::Enum)));

    // The descriptor has the variant names, for a host tool.
    let FieldKind::Enum(variants) = Regs::FIELDS[0].kind else { panic!() };
    assert_eq!((variants[1].name, variants[1].value), ("Hold", 2));
}
```

# Requirements

- An enum with `#[repr(u8)]`. No other repr is accepted.
- Unit variants only, and at least one. Discriminants can be written out or left to count up from 0.
- `Copy` and `Clone`, usually through `#[derive(Copy, Clone)]`. The cell's `get` and `set` move the value by copy.

The derive reads `#[default]` on a variant, the same attribute that `#[derive(Default)]` uses. It has no attribute of its own.

# What it generates

- An impl of `control_table::Scalar`, so the cell's `get` and `set` take the token of a field of this type.
- A hidden impl that the `Block` derive reads, with the starting value, the valid bytes and the variant names.

It adds nothing else to the enum itself.

# Compile errors

- No `#[repr(u8)]`, or another repr like `u16` or `i8` ("Enum derive requires #[repr(u8)]").
- The type is not an enum ("Enum can only be derived for enums").
- A variant has fields ("Enum derive requires unit variants only").
- The enum has no variants ("Enum derive requires at least one variant").
- The enum is not `Copy` (E0277, "the trait bound `Mode: Copy` is not satisfied").
