// Guards: the bytes of a plain table cannot be held across a write to it.
// Refused by: `as_bytes` borrows the table shared, `share` borrows it exclusive (E0502).
#![allow(unused)]
use control_table::RegisterFile;

include!("support/table.rs");

fn main() {
    let mut t = Regs::new();
    let live = t.as_bytes();
    t.share()
        .write(addr::config::limits::MAX_RATIO, &[1])
        .unwrap();
    assert_eq!(live[2], 0);
}
