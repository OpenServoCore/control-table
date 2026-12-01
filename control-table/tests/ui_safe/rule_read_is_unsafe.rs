// Hole: `View::read_fixed`, `check_cmp` and `check_allowed` load table bytes at
// whatever address and width they are given, from safe code.
// Refused by: all three are `unsafe fn` (E0133).
#![allow(unused)]

fn main() {
    let bytes = [0u8; 4];
    // SAFETY: `bytes` outlives the view and nothing stores to it.
    let view = unsafe { control_table::__private::View::new(bytes.as_ptr(), 4, 0, &[]) };
    let _ = view.read_fixed(1, 2);
    let _ = control_table::__private::check_allowed(&view, 0, &[0, 1]);
    let _ = control_table::__private::check_cmp(&view, 0, 2, 0);
}
