# Flags and bit fields

A register often holds a set of flags, like the faults the firmware has seen, or a few small values packed into one integer. There is a way to give each of them its own type.

## Flag sets

Turn on the `bitflags` feature and add `bitflags` 2 to the project's `Cargo.toml`. Declare the type as a struct that holds one integer, derive `Flags` on it, and give it its flags with `bitflags! { impl ... }`. The type is then a field type like an enum, and a field of it needs no attribute.

```rust
# #[cfg(feature = "bitflags")]
# mod example {
use bitflags::bitflags;
use control_table::{Block, Error, Flags, RegisterFile, Table, ValidationKind};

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
# mod status {
#     use super::Status;
#     use control_table::Section;
#     #[repr(C)]
#     #[derive(Section)]
#     #[ct_section(base = 0, size = 2)]
#     pub struct StatusSection {
#         pub status: Status,
#     }
# }
# #[repr(C)]
# #[derive(Table)]
# #[ct_table(size = 2)]
# pub struct Regs {
#     pub status: status::StatusSection,
# }

static REGS: RegsCell = RegsCell::new();

# pub fn main() {
use addr::status::status as a;
use field::status::status as f;

// The host turns on two faults. Bit 3 is not a fault, so that write is
// refused.
REGS.write(a::FAULT_MASK, &[0b011]).unwrap();
let refused = REGS.write(a::FAULT_MASK, &[0b1000]);
assert_eq!(refused, Err(Error::Validation(ValidationKind::Compare)));

// The firmware reads and sets the fields as `Fault`.
let mask = REGS.get(f::FAULT_MASK);
assert_eq!(mask, Fault::OVER_CURRENT | Fault::OVER_TEMP);
REGS.set(f::FAULT, Fault::OVER_TEMP & mask);
# }
# }
# fn main() {
#     #[cfg(feature = "bitflags")]
#     example::main();
# }
```

A field of a `Flags` type works like this:

- The host cannot set a bit the type does not define. A write with such a bit is refused with [`ValidationKind::Compare`]. The type defines the bits of every flag it declares, named or not.
- `get` returns the type and `set` takes it. Each is one load or one store, the same as for an integer of that width.
- The firmware can store any bits, unknown ones too, and the host reads them back. `bitflags` keeps unknown bits as part of the value, so this is never undefined behavior.
- A read-only field has no rule. A writable one has one compare rule, or one per element of an array.
- The field's descriptor has the kind [`FieldKind::Flags`], with the name and bits of each named flag, so a host tool can print the names.

`bits = mask` on the field replaces the type's mask, and `max_ones = n` adds a rule. A flags field takes no other compare key. If the host should be able to write any bits, add `const _ = !0;` to the type. That is how `bitflags` says that the bits are defined somewhere else, and the field then gets no rule at all.

Without the feature, use one integer field with `bits = mask` for a set of flags. The host's write check is the same, but `get` returns the integer and the descriptor has no flag names.

## Packed bit fields

For a few small values in one integer, like two gains in a `u16`, keep the field an integer and name the packed type with `as`. `get` and `set` then take and return that type, and convert with `From`. Everything else sees the integer. That is the plain table, the rules, the descriptor and the hooks.

```rust
use bitfield_struct::bitfield;
use control_table::{Block, RegisterFile, Table};

#[bitfield(u16)]
pub struct Gains {
    pub p: u8,
    pub d: u8,
}

#[repr(C)]
#[derive(Block)]
pub struct Tuning {
    #[ct_field(as = Gains)]
    pub gains: u16,
}
# mod tuning {
#     use super::Tuning;
#     use control_table::Section;
#     #[repr(C)]
#     #[derive(Section)]
#     #[ct_section(base = 0, size = 2)]
#     pub struct TuningSection {
#         pub tuning: Tuning,
#     }
# }
# #[repr(C)]
# #[derive(Table)]
# #[ct_table(size = 2)]
# pub struct Regs {
#     pub tuning: tuning::TuningSection,
# }

# fn main() {
let regs = RegsCell::new();
let f = field::tuning::tuning::GAINS;

regs.set(f, Gains::new().with_p(12).with_d(3));
assert_eq!(regs.get(f).p(), 12);

// The host and the plain table see the `u16`.
let mut bytes = [0u8; 2];
regs.read(addr::tuning::tuning::GAINS, &mut bytes).unwrap();
assert_eq!(bytes, [12, 3]);
assert_eq!(regs.into_inner().tuning.tuning.gains, 0x030C);
# }
```

A type from `bitfield-struct`, or from `modular-bitfield` with `#[repr(u16)]`, already converts both ways. For another type, write `From<u16> for Gains` and `From<Gains> for u16` by hand. The build fails if either one is missing.

The table holds the integer and not the packed type, because a host can write any integer the rules let through. The derive knows the packed type only by name, so it cannot check that every such integer is a valid value of that type.
