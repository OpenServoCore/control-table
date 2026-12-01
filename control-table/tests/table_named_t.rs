// A table may carry any name: the generated `get` and `set` keep their type
// parameters out of the user's namespace. `S`, `T` and `R` are the names of
// `Field`'s own parameters.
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

mod named_r {
    use control_table::{Block, Table};

    #[repr(C)]
    #[derive(Block)]
    pub struct LimitsR {
        #[ct_field(as = super::Ratio)]
        pub ratio: u16,
        pub target: u16,
    }

    mod config {
        use super::LimitsR;
        use control_table::Section;

        #[repr(C)]
        #[derive(Section)]
        #[ct_section(base = 0x0000, size = 4)]
        pub struct Config {
            pub limits: LimitsR,
        }
    }

    #[repr(C)]
    #[derive(Table)]
    #[ct_table(size = 4)]
    pub struct R {
        pub config: config::Config,
    }

    pub static REGS: RCell = RCell::new();
}

#[derive(Copy, Clone, PartialEq, Debug)]
pub struct Ratio(u16);

impl From<u16> for Ratio {
    fn from(v: u16) -> Self {
        Ratio(v)
    }
}

impl From<Ratio> for u16 {
    fn from(v: Ratio) -> u16 {
        v.0
    }
}

#[test]
fn a_table_named_r_reads_and_sets_its_fields() {
    use named_r::{REGS, field::config::limits as f};
    REGS.set(f::TARGET, 300);
    REGS.set(f::RATIO, Ratio(7));
    assert_eq!(REGS.get(f::TARGET), 300);
    assert_eq!(REGS.get(f::RATIO), Ratio(7));
}
