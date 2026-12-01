# Staged writes

A staged write is checked now and stored later. [`RegisterFile::stage`] runs the same checks as `write`, then copies the bytes into a [`StagedWrites`] buffer instead of the table. [`RegisterFile::commit_staged`] stores every staged write, oldest first, and empties the buffer. Use it for a group of writes that should take effect together.

A [`Snapshot`] marks a point in the buffer. [`StagedWrites::revert_to`] drops everything staged after it. This is the way to back out of a message that fails halfway through. A snapshot that is used after its buffer was cleared or reverted to an earlier point does no harm. It keeps or drops whole writes, never part of one.

```rust
# use control_table::{Block, Error, RegisterFile, StagedWrites, Table, ValidationKind};
# #[repr(C)]
# #[derive(Block)]
# pub struct Limits {
#     #[ct_field(le = 100u8)]
#     pub max_ratio: u8,
#     pub id: u8,
# }
# mod config {
#     use super::Limits;
#     use control_table::Section;
#     #[repr(C)]
#     #[derive(Section)]
#     #[ct_section(base = 0, size = 2)]
#     pub struct Config {
#         pub limits: Limits,
#     }
# }
# #[repr(C)]
# #[derive(Table)]
# #[ct_table(size = 2)]
# pub struct Regs {
#     pub config: config::Config,
# }
# fn main() {
use addr::config::limits::{ID, MAX_RATIO};

let regs = RegsCell::new();
let mut staged = StagedWrites::<RegsCell>::new();

regs.stage(MAX_RATIO, &[50], &mut staged).unwrap();
assert_eq!(regs.get(field::config::limits::MAX_RATIO), 0); // not stored yet

// A second message stages one good write, then a bad one. Back out of
// the whole message.
let snap = staged.snapshot();
regs.stage(ID, &[7], &mut staged).unwrap();
let bad = regs.stage(MAX_RATIO, &[200], &mut staged);
assert_eq!(bad, Err(Error::Validation(ValidationKind::Compare)));
staged.revert_to(&snap);

regs.commit_staged(&mut staged);
let mut bytes = [0u8; 2];
regs.read(MAX_RATIO, &mut bytes).unwrap();
assert_eq!(bytes, [50, 0]);
assert!(staged.is_empty());
# }
```

Each staged write is checked against the table as it is when the write is staged. It does not see writes staged before it, and `commit_staged` does not check again. So two staged writes that each pass a cross-field rule alone can still break it together.

A `StagedWrites` buffer carries the type of the table it was staged on. Only that table type can stage into it and commit it.

The buffer has a fixed size, set by two const parameters of the type. `StagedWrites<RegsCell, 512, 32>` holds up to 512 bytes of data in at most 32 writes. `StagedWrites<RegsCell>` uses the defaults, 256 bytes and 16 writes. When the buffer is full, `stage` returns [`Error::StagingFull`] and stages nothing.
