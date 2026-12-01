// Guards: every function that stores unchecked bytes, makes a field token, or
// loads table bytes at an address it is given stays an `unsafe fn`. Each call
// below would reach undefined behavior from safe code if its function were
// safe.
// Refused by: E0133 on each call.
#![allow(unused)]
use control_table::__private::{View, check_allowed, check_cmp, load_field, store_field};
use control_table::{Field, RegisterFile, StagedWrites};

include!("support/table.rs");

fn main() {
    let mode = addr::config::limits::MODE;
    let mut staged = StagedWrites::<RegsCell>::new();

    // An unchecked byte into an enum field, now or at the next commit.
    REGS.store_split(mode, &[9], &[]);
    let _ = REGS.stage_split_unchecked(mode, &[9], &[], &mut staged);

    // A hand-made token types any byte as an enum.
    let forged: Field<config::Config, Mode> = Field::new(0);

    // A view over any pointer, and loads through it at any address and width.
    let view = View::new(core::ptr::null(), 4, 0, &[]);
    let _ = view.read_fixed(1, 2);
    let _ = check_allowed(&view, 0, &[0, 1]);
    let _ = check_cmp(&view, 0, 2, 0);

    // A typed load or store through any pointer.
    let p = core::ptr::null_mut::<Mode>();
    let _ = load_field(p);
    store_field(p, Mode::Run);
}
