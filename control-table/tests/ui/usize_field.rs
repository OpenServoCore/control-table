// A pointer-sized field: the host and the device would lay it out differently.
use control_table::Block;

#[repr(C)]
#[derive(Block)]
pub struct Counts {
    pub total: usize,
}

fn main() {}
