// Hole: `StagedWrites::push` stages unchecked bytes that `commit_staged` then stores.
// Refused by: `push` and `push_split` are private (E0624).
#![allow(unused)]
use control_table::{RegisterFile, StagedWrites};

include!("support/table.rs");

fn main() {
    let mut staged = StagedWrites::new();
    staged.push(addr::config::limits::MODE, &[9]).unwrap();
    REGS.commit_staged(&mut staged);
}
