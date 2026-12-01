// With `abs` both sides are magnitudes, so `ge = -5i8` would mean `|x| >= 5`.
use control_table::Block;

#[repr(C)]
#[derive(Block)]
pub struct Trim {
    #[ct_field(ge = -5i8, le = 5i8, abs)]
    pub trim: i8,
}

fn main() {}
