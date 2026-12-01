// Hole: `with` inside `with_mut` aliases the `&mut` to the table.
// Refused by: `RegionStorage`, `with` and `with_mut` no longer exist (E0432, E0599).
#![allow(unused)]
use control_table::RegionStorage;

include!("support/table.rs");

fn main() {
    REGS.with_mut(|t| {
        let seen = REGS.with(|u| u.config.limits.max_ratio);
        t.config.limits.max_ratio = seen + 1;
    });
}
