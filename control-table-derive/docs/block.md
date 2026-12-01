Derives a block from a `#[repr(C)]` struct of fields.

A block groups fields that belong together. Blocks go inside a section (see `Section`), and the field addresses come out of the section's `addr` module.

```rust
use control_table::{Block, Enum, Error, RegisterFile, Table, ValidationKind};

#[repr(u8)]
#[derive(Copy, Clone, Enum)]
pub enum Mode {
    Idle = 0,
    Run = 1,
}

#[repr(C)]
#[derive(Block)]
pub struct Motor {
    #[ct_field(access = ro)]
    pub model: u16,
    #[ct_field(within = (-100i16, 100i16))]
    pub trim: i16,
    #[ct_field(le = 100u8)]
    pub max_ratio: u8,
    // A compare against another field of the same width, ratio <= max_ratio.
    #[ct_field(le = &motor::addr::motor::MAX_RATIO)]
    pub ratio: u8,
    pub mode: Mode,
    pub enabled: bool,
    #[ct_field(bits = 0x0Fu8)]
    pub flags: u8,
    #[ct_field(skip)]
    pub _rsvd: [u8; 3],
}

mod motor {
    use super::Motor;
    use control_table::Section;

    #[repr(C)]
    #[derive(Section)]
    #[ct_section(base = 0, size = 12)]
    pub struct MotorSection {
        pub motor: Motor,
    }
}

#[repr(C)]
#[derive(Table)]
#[ct_table(size = 12)]
pub struct Regs {
    pub motor: motor::MotorSection,
}

fn main() {
    use addr::motor::motor as a;
    let regs = RegsCell::new();
    let refused = Err(Error::Validation(ValidationKind::Compare));

    assert_eq!(regs.write(a::TRIM, &(-100i16).to_le_bytes()), Ok(()));
    assert_eq!(regs.write(a::TRIM, &101i16.to_le_bytes()), refused);

    regs.write(a::MAX_RATIO, &[50]).unwrap();
    assert_eq!(regs.write(a::RATIO, &[50]), Ok(()));
    assert_eq!(regs.write(a::RATIO, &[51]), refused);

    assert_eq!(regs.write(a::FLAGS, &[0x10]), refused);
    assert_eq!(
        regs.write(a::MODE, &[2]),
        Err(Error::Validation(ValidationKind::Enum))
    );
    assert_eq!(regs.write(a::MODEL, &[1, 0]), Err(Error::Access));
}
```

# Requirements

- A struct with named fields and `#[repr(C)]`. `#[repr(align(N))]` may be added. `#[repr(packed)]` and other reprs are refused.
- No padding. The field sizes must add up to the struct size. Order the fields so each is naturally aligned, or fill gaps with `#[ct_field(skip)]` reserved fields.
- Each field is an integer (`u8` to `u128`, `i8` to `i128`), `f32`, `f64`, `bool`, a type with `#[derive(Enum)]` or `#[derive(Flags)]`, or an array of those. `usize` and `isize` are refused, since their size differs between the device and the host.
- The block and the section that holds it are in the same crate. They can be in different modules and in any order.

Every field that is not skipped gets an address constant and a field token. The cell's `get` and `set` take only the token of a field of 1, 2 or 4 bytes (a `control_table::Scalar` type) or of one array element. A wider field moves through the byte methods.

# Field attribute `#[ct_field(...)]`

Keys are separated by commas, as in `#[ct_field(ge = 1u8, le = 9u8)]`.

| Key | Meaning |
|-----|---------|
| `access = rw` | The host can read and write the field. This is the default. |
| `access = ro` | The host can read the field but not write it. A read-only field takes no compare keys. |
| `skip` | The bytes are not a field. They get no address constant, no descriptor and no rules, and the host cannot write them. The host can still read them. Use it for reserved bytes. |
| `lt = V`, `le = V`, `gt = V`, `ge = V`, `eq = V`, `ne = V` | A compare rule, `field < V`, `field <= V` and so on. |
| `bits = M` | Every bit set in the field must also be set in the mask `M`. |
| `max_ones = N` | At most `N` bits of the field are set. |
| `within = (LO, HI)` | `LO <= field <= HI`, as one rule. `LO` and `HI` each follow the rules for `V`. A constant must fit in `i16`, or the build fails. |
| `abs` | Every compare on the field uses absolute values on both sides, so `le = 5i8, abs` means `-5 <= field <= 5`. A constant bound is then a magnitude, so a negative one fails the build. It works on signed fields only and has no effect on an unsigned one. It cannot be used with `within`. |
| `off_pair` | Every compare on the field also passes while this field and its partner both read 0. The partner is the other half of the pair aligned to twice the field width, at address `addr ^ width`, and it must be one field of the same width. Use it for a pair of limits where both 0 means "off". |
| `hook = method` | Call `method` of the block's hook trait when a write covers the field. Needs `#[ct_block(hooks = Trait)]`. |
| `hook = Trait::method` | The same, with the trait named in place. |
| `as = Type` | `get` and `set` take and return `Type` for this integer field, and convert with `From`. The table, its rules, the descriptor and hooks still see the integer. The field must be a `u8`, `u16`, `u32`, `i8`, `i16` or `i32`, or an array of one, and `Type` must convert to and from that integer with `From`. |

The right side `V` of a compare is one of these:

- A constant expression, like `100u8`, `-5i8` or `MAX_RATIO`. It must be a value the field's type can hold, or the build fails. With `abs` it is a magnitude, from 0 up.
- A reference to another field's address constant, like `&config::addr::limits::MAX_RATIO`. The rule then compares against that field's current value, read with this field's width and sign. The other field must be one field of the same width, or the `Table` derive fails the build. Both fields are best given the same type.

More rules:

- Compare keys (`lt` to `within`) work on `u8`, `u16`, `i8`, `i16` and `i32` fields only, and only on `rw` fields. A field of a `Flags` type takes `bits` and `max_ones` too.
- A field can carry several compare keys. Each one is a separate rule, and all must pass.
- A `bool` field only takes 0 or 1, and an `Enum` field only takes its variants. The derive adds these rules on its own for `rw` fields. An array of `bool` or of an enum, nested arrays included, gets one rule per element. Each of these bytes uses one of the table's 255 enum rule slots.
- A field of a `Flags` type only takes the bits its type defines. The derive adds this rule on its own for `rw` fields, one per element of an array, and each uses one of the table's 255 compare rule slots. The `Flags` docs have the details.
- The field's descriptor takes `min` and `max` from compares with a constant on the right. `gt` and `lt` are turned into inclusive bounds. Only one constant bound per side is allowed, so `le = 10u8, lt = 20u8` on one field is an error.

# Block attribute `#[ct_block(...)]`

| Key | Meaning |
|-----|---------|
| `hooks = Trait` | The trait whose methods `hook = method` names. |

A hook method takes `&mut self` and the field's value, as in `fn on_mode(&mut self, v: Mode)`. The value is passed by copy, so the field type must be `Copy`. The section and the table that hold a hooked block need no attribute for it. The table's `run_hooks` takes any value that implements the hook traits of all its blocks.

# What it generates

- `const fn new()`. Integers start at 0, `bool` at `false`, floats at 0.0 and arrays element by element. An `Enum` type starts at its `#[default]` variant, or its first one, and a `Flags` type starts empty.
- The field address constants, which appear in the section's `addr` module, and the field tokens, which appear in its `field` module. Each is the field name in upper case, like `MAX_RATIO`. A token has the type `Field<Section, F>`, where `F` is the field's type. A field with `as = Type` gets a `Field<Section, Type, F>`. A skipped field gets neither.
- Hidden items that the other derives use. These are impls of hidden traits for the layout, the hooks and each field's type, and a macro with the struct's name that the `Section` derive reads. The macro is not exported from the crate.

# Compile errors

- The struct has no `#[repr(C)]`, or has `#[repr(packed)]` or another repr.
- The type is not a struct with named fields.
- The struct has padding ("Block struct has repr(C) padding").
- A field type is not a primitive and has neither `#[derive(Enum)]` nor `#[derive(Flags)]` (E0277, "`Mode` cannot be a table field").
- A compare key on a `skip` or `ro` field, or on a type other than `u8`, `u16`, `i8`, `i16`, `i32`.
- A compare key other than `bits` and `max_ones` on a `Flags` field, or any compare key on an `Enum` field ("A `Flags` field takes only the `bits` and `max_ones` keys, and an `Enum` field takes no compare keys").
- Two constant bounds on the same side of one field.
- A constant the field's type cannot hold ("a compare constant does not fit the field's type"), a negative constant with `abs`, a `bits` mask wider than the field, or `max_ones` past the field's bit count.
- A `usize` or `isize` field.
- `within` without a `(lo, hi)` pair, `within` with `abs`, or a `within` constant outside `i16`.
- `off_pair` on a field without compare keys.
- `as = Type` on a field that is not an integer ("`as = Type` needs an integer field").
- `as = Type` where `Type` does not convert both ways with the field's integer (E0277, "the trait bound `u16: From<Gains>` is not satisfied").
- `hook = method` without `#[ct_block(hooks = ...)]`.
- An unknown `access` value, or an unknown key.

Three more errors come from the `Table` derive, since only the table knows every field. They are a compare against a field of another width, an `off_pair` partner of another width, and more than 255 enum or `bool` bytes. The `Table` docs quote the messages.
