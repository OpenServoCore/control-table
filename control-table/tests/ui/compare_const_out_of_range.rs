// A bound the field's type cannot reach: the rule would never fail.
use control_table::Block;

#[repr(C)]
#[derive(Block)]
pub struct Limits {
    #[ct_field(le = 300)]
    pub ratio: u8,
}

fn main() {}
