// Hole: `View::new` is a safe fn and `read_fixed` dereferences its pointer.
// Refused by: `View::new` and `View::new_split` are `unsafe fn` (E0133).
#![allow(unused)]

fn main() {
    let view = control_table::__private::View::new(core::ptr::null(), 4, 0, &[]);
    let _ = view.read_fixed(0, 4);
}
