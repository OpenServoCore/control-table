// Hole: `read` hands out `&[u8]` into the table while `write(&self)` can change it.
// Refused by: the cell's `read` copies into a caller buffer and returns no slice (E0308).
#![allow(unused)]
use control_table::RegisterFile;

include!("support/table.rs");

fn main() {
    let a = addr::config::limits::MAX_RATIO;
    let live: &[u8] = REGS.read(a, 1).unwrap();
    REGS.write(a, &[1]).unwrap();
    assert_eq!(live[0], 0);
}
