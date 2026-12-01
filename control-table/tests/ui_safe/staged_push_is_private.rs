// Guards: staging unchecked bytes that `commit_staged` then stores.
// Refused by: `push_split` is private (E0624).
#![allow(unused)]
use control_table::{RegisterFile, StagedWrites};

include!("support/table.rs");

fn main() {
    let mut staged = StagedWrites::<RegsCell>::new();
    staged
        .push_split(addr::config::limits::MODE, &[9], &[])
        .unwrap();
    REGS.commit_staged(&mut staged);
}
