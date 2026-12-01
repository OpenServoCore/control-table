// Guards: `get` and `set` take no field wider than 4 bytes, which one access cannot move.
// Refused by: `u64` is not `Scalar`, so `get` and `set` do not take its token (E0277).
#![allow(unused)]

#[repr(C)]
#[derive(control_table::Block)]
pub struct Totals {
    pub total: u64,
}

pub mod stats {
    use super::Totals;

    #[repr(C)]
    #[derive(control_table::Section)]
    #[ct_section(base = 0, size = 8)]
    pub struct Stats {
        pub totals: Totals,
    }
}

#[repr(C)]
#[derive(control_table::Table)]
#[ct_table(size = 8)]
pub struct Wide {
    pub stats: stats::Stats,
}

fn main() {
    let cell = WideCell::new();
    let _ = cell.get(field::stats::totals::TOTAL);
}
