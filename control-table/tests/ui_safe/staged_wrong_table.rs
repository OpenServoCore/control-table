// Guards: writes staged and checked on one table cannot be committed to another.
// Refused by: `StagedWrites<M>` carries its table type (E0308).
#![allow(unused)]
use control_table::{RegisterFile, StagedWrites};

include!("support/table.rs");

fn main() {
    let mut staged = StagedWrites::<other::OtherCell>::new();
    other::OTHER
        .stage(other::addr::aux::flags::A, &[9], &mut staged)
        .unwrap();
    REGS.commit_staged(&mut staged);
}
