# Reading and setting a field

The firmware reads and sets fields by name with `get` and `set` on the cell, and a [`Field`] token from the generated `field` module. A token knows the field's address and type, so `get` returns a value of the field's own type and `set` takes one. Each call is one load or one store of the whole field.

`get` and `set` do not run the access checks or the rules. Read-only and compare rules are for the host, and the firmware can set any field. Rust's types already keep a `bool` or enum field valid.

```
# use control_table::{Block, RegisterFile, Table};
# #[repr(C)]
# #[derive(Block)]
# pub struct Limits {
#     #[ct_field(access = ro)]
#     pub model: u16,
#     #[ct_field(le = 100u8)]
#     pub max_ratio: u8,
#     pub enabled: bool,
#     pub points: [u16; 2],
# }
# mod config {
#     use super::Limits;
#     use control_table::Section;
#     #[repr(C)]
#     #[derive(Section)]
#     #[ct_section(base = 0, size = 8)]
#     pub struct Config {
#         pub limits: Limits,
#     }
# }
# #[repr(C)]
# #[derive(Table)]
# #[ct_table(size = 8)]
# pub struct Regs {
#     pub config: config::Config,
# }
static REGS: RegsCell = RegsCell::new();

# fn main() {
use field::config::limits as f;

// The firmware sets a read-only field. The host cannot write it.
REGS.set(f::MODEL, 0x0102);
REGS.set(f::ENABLED, true);
assert_eq!(REGS.get(f::MODEL), 0x0102);
assert!(REGS.get(f::ENABLED));

// An array field gives a token per element.
for (i, point) in f::POINTS.elems().enumerate() {
    REGS.set(point, 100 * i as u16);
}
assert_eq!(REGS.get(f::POINTS.at(1).unwrap()), 100);

// The host sees the same bytes by address.
let mut bytes = [0u8; 2];
REGS.read(addr::config::limits::MODEL, &mut bytes).unwrap();
assert_eq!(bytes, [0x02, 0x01]);
# }
```

A token for an array field has [`at`](Field::at), which returns the token of one element, and [`elems`](Field::elems), which walks them all. [`addr`](Field::addr) returns the same address as the field's `addr` constant.

`get` and `set` take a field of 1, 2 or 4 bytes. Those are the [`Scalar`] types `u8`, `i8`, `u16`, `i16`, `u32`, `i32`, `f32` and `bool`, and every [`Enum`] and `Flags` type. A wider field, like a `u64`, has a token too, but `get` and `set` refuse it at compile time. Such a field is read with the byte methods instead.

A token only works on a cell whose table holds the token's section. A token from one table does not compile against another table's cell.
