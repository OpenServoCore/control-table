// Hole: `store_split` skips the checks and can store an invalid enum byte.
// Refused by: `store_split` is an `unsafe fn` (E0133).
#![allow(unused)]
use control_table::RegisterFile;

include!("support/table.rs");

fn main() {
    REGS.store_split(addr::config::limits::MODE, &[9], &[]);
}
