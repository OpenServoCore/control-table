Makes a `bitflags` type a table field. It needs the `bitflags` feature of `control-table`.

Declare the type as a struct that holds one integer, derive `Flags` on it, and give it its flags with `bitflags! { impl Name: u8 { ... } }`. A block field of the type then needs no attribute. The host can only set the bits the type defines, `get` and `set` move the field with one load or one store, and the field's descriptor lists the flag names.

```rust
use bitflags::bitflags;
use control_table::{Block, Error, FieldKind, Flags, RegisterFile, Table, ValidationKind};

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
    #[ct_field(access = ro)]
    pub fault: Fault,
    pub fault_mask: Fault,
}

mod status {
    use super::Status;
    use control_table::Section;

    #[repr(C)]
    #[derive(Section)]
    #[ct_section(base = 0, size = 2)]
    pub struct StatusSection {
        pub status: Status,
    }
}

#[repr(C)]
#[derive(Table)]
#[ct_table(size = 2)]
pub struct Regs {
    pub status: status::StatusSection,
}

fn main() {
    use addr::status::status as a;
    use field::status::status as f;
    let regs = RegsCell::new();

    regs.write(a::FAULT_MASK, &[0b101]).unwrap();
    assert_eq!(regs.get(f::FAULT_MASK), Fault::OVER_CURRENT | Fault::STALL);

    // Bit 3 is not a flag of `Fault`.
    let refused = Err(Error::Validation(ValidationKind::Compare));
    assert_eq!(regs.write(a::FAULT_MASK, &[0b1000]), refused);

    regs.set(f::FAULT, Fault::OVER_TEMP);
    let FieldKind::Flags(flags) = Regs::FIELDS[0].kind else { panic!() };
    assert_eq!((flags[1].name, flags[1].mask), ("OVER_TEMP", 0b010));
}
```

# Requirements

- The `bitflags` feature of `control-table`, and `bitflags` 2 in the project's own `Cargo.toml`.
- A tuple struct with one field, a `u8`, `u16`, `u32`, `i8`, `i16` or `i32`, that gets its flags from `bitflags! { impl Name: u8 { ... } }` with the same integer.
- `Copy` and `Clone`, usually in the same derive list. The cell's `get` and `set` move the value by copy.

The struct is declared outside `bitflags!`. A struct that the macro declares itself, as in `bitflags! { pub struct Fault: u8 { ... } }`, has a field of a type the macro keeps private, so the derive refuses it. This is the form `bitflags` documents for a derive from another crate.

# What it checks at build time

The struct's one field is the integer it names, the type's bits are the same integer, and the struct is as large as the integer and aligned to its size. So a value of the type is the same bytes as its integer, and every bit pattern is a valid value.

# Rules on a field of the type

- A field the host can write gets one `bits` rule. Its mask is every bit the type defines, which is what `all()` returns. That counts named flags, composite flags and bits declared with `const _ = ...`. A write that sets any other bit is refused with `ValidationKind::Compare`.
- A type whose bits cover the whole width gets no rule, since the rule could never fail. Add `const _ = !0;` to a type whose bits are all defined somewhere else, and the host can then write any value.
- A read-only field gets no rule.
- `#[ct_field(bits = M)]` on the field replaces the type's mask with `M`. `#[ct_field(max_ones = N)]` adds a rule. No other compare key is allowed.
- An array of the type gets one rule per element.
- Each rule uses one of the table's 255 compare rule slots.

`set` stores any bits the firmware gives it, unknown ones included, and `get` returns them. `bitflags` keeps unknown bits as part of the value, so this is never undefined behavior.

The field's descriptor has the kind `FieldKind::Flags`, with the name and bits of every named flag in declaration order. An array of the type has the same kind, with the number of elements in the descriptor's `count`.

# What it generates

- An impl of `control_table::Scalar`, so the cell's `get` and `set` take the token of a field of this type.
- A hidden impl that the `Block` derive reads. It has the field's starting value, which is `empty()`, the mask for the host's `bits` rule and the flag names for the descriptor.

# Compile errors

- The type is not a tuple struct with one small integer ("`Flags` is derived on a struct that holds one integer, like `pub struct Fault(u8);`"). A struct that `bitflags!` declares itself and bits wider than 4 bytes, like `u64`, get this error too.
- The struct's integer is not the type of its bits (E0308).

Using the type wrong in a block fails too:

- A `bitflags` type without `Flags` as a block field (E0277, "`Fault` cannot be a table field").
- A compare key other than `bits` and `max_ones`, or `abs` or `off_pair`, on a field of the type ("A `Flags` field takes only the `bits` and `max_ones` keys").
