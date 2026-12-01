// Hole: `stage_split_unchecked` skips the checks, so a commit can store an
// invalid enum byte.
// Refused by: `stage_split_unchecked` is an `unsafe fn` (E0133).
#![allow(unused)]
use control_table::{RegisterFile, StagedWrites};

include!("support/table.rs");

fn main() {
    let mut staged = StagedWrites::<RegsCell>::new();
    let _ = REGS.stage_split_unchecked(addr::config::limits::MODE, &[9], &[], &mut staged);
}
