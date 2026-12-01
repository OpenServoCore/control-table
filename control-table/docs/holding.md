# Two ways to hold a table

There are two ways to hold a table, and the choice depends on who uses it.

The **plain table** is the `Regs` struct itself. Use it when one context owns the table, or when the caller guards it with a lock of its own, like a `critical_section::Mutex<RefCell<Regs>>`. Its fields are read and changed with ordinary borrows, the same as any other struct. `as_bytes` returns the register map as a byte array. `share` takes `&mut self` and returns a `&RegsCell` for as long as that borrow lasts, so the host-side byte methods work on a plain table too.

```
# use control_table::{Block, Error, RegisterFile, Table, ValidationKind};
# #[repr(C)]
# #[derive(Block)]
# pub struct Limits {
#     #[ct_field(access = ro)]
#     pub model: u16,
#     #[ct_field(le = 100u8)]
#     pub max_ratio: u8,
#     pub spare: u8,
# }
# mod config {
#     use super::Limits;
#     use control_table::Section;
#     #[repr(C)]
#     #[derive(Section)]
#     #[ct_section(base = 0, size = 4)]
#     pub struct Config {
#         pub limits: Limits,
#     }
# }
# #[repr(C)]
# #[derive(Table)]
# #[ct_table(size = 4)]
# pub struct Regs {
#     pub config: config::Config,
# }
# fn main() {
let mut regs = Regs::new();
regs.config.limits.model = 0x0102;
assert_eq!(regs.as_bytes(), &[0x02, 0x01, 0, 0]);

// The byte methods run the same checks on a plain table.
let a = addr::config::limits::MAX_RATIO;
regs.share().write(a, &[80]).unwrap();
let too_big = regs.share().write(a, &[200]);
assert_eq!(too_big, Err(Error::Validation(ValidationKind::Compare)));
assert_eq!(regs.config.limits.max_ratio, 80);
# }
```

The **shared cell** is `RegsCell`. Use it when the main loop and interrupt handlers use the same table without a lock. Put it in a `static`. Every method takes `&self`, and no method hands out a reference into the table. The firmware reads and sets fields with `get` and `set`, and the host side goes through the byte methods. [What a reader sees](#what-a-reader-sees) explains what a context that interrupts another one gets.

A table can move between the two. `RegsCell::from_table` wraps a plain table in a cell, `into_inner` takes it back out, and `get_mut` borrows the plain table through a `&mut RegsCell`.
