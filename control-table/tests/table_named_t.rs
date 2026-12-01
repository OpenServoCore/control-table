// A table may carry any name: the generated `get` and `set` keep their type
// parameters out of the user's namespace.
use control_table::{Block, RegisterFile, Table};

#[repr(C)]
#[derive(Block)]
pub struct Limits {
    pub max_ratio: u8,
    pub enabled: bool,
    pub target: u16,
}

mod config {
    use super::Limits;
    use control_table::Section;

    #[repr(C)]
    #[derive(Section)]
    #[ct_section(base = 0x0000, size = 4)]
    pub struct Config {
        pub limits: Limits,
    }
}

#[repr(C)]
#[derive(Table)]
#[ct_table(size = 4)]
pub struct T {
    pub config: config::Config,
}

static REGS: TCell = TCell::new();

#[test]
fn a_table_named_t_reads_and_sets_its_fields() {
    REGS.set(field::config::limits::TARGET, 300);
    REGS.set(field::config::limits::ENABLED, true);
    assert_eq!(REGS.get(field::config::limits::TARGET), 300);
    assert!(REGS.get(field::config::limits::ENABLED));
    REGS.write(addr::config::limits::MAX_RATIO, &[7]).unwrap();
    assert_eq!(REGS.get(field::config::limits::MAX_RATIO), 7);
}
