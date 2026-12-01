# Write hooks

A hook is a method on a user-defined trait that gets the new value of a field after a write. Tag the field with `#[ct_field(hook = method)]` and name the trait with `#[ct_block(hooks = Trait)]`. The section and the table need nothing more.

The crate does not call hooks on its own. After a write or a commit, call `run_hooks(addr, len, &mut hooks)` on the cell, or on the plain table, with the span that was written. Every hooked field that overlaps the span gets its method called with the field's value. `hooks` is any value that implements the hook traits of the table's blocks. When blocks name different traits, it implements them all. The `hooks` example in the repository has the full setup, and the [`Block`] derive docs have the attribute details.

```rust
# use control_table::{Block, RegisterFile, Table};
pub trait Hooks {
    fn on_mode(&mut self, v: u8);
}

#[repr(C)]
#[derive(Block)]
#[ct_block(hooks = Hooks)]
pub struct Drive {
    #[ct_field(hook = on_mode)]
    pub mode: u8,
    pub spare: u8,
}
# mod control {
#     use super::Drive;
#     use control_table::Section;
#     #[repr(C)]
#     #[derive(Section)]
#     #[ct_section(base = 0, size = 2)]
#     pub struct Control {
#         pub drive: Drive,
#     }
# }
# #[repr(C)]
# #[derive(Table)]
# #[ct_table(size = 2)]
# pub struct Regs {
#     pub control: control::Control,
# }

struct Seen(Option<u8>);

impl Hooks for Seen {
    fn on_mode(&mut self, v: u8) {
        self.0 = Some(v);
    }
}

# fn main() {
let regs = RegsCell::new();
let a = addr::control::drive::MODE;
regs.write(a, &[3]).unwrap();

let mut seen = Seen(None);
regs.run_hooks(a, 1, &mut seen);
assert_eq!(seen.0, Some(3));
# }
```
