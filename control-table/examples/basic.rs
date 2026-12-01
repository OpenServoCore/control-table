// The README example: a one-section table on a cell, checked host writes,
// typed reads with field tokens, and a staged write.
//
// cargo run --example basic

use control_table::{Block, Enum, Error, RegisterFile, StagedWrites, Table, ValidationKind};

#[repr(u8)]
#[derive(Copy, Clone, PartialEq, Debug, Enum)]
pub enum Mode {
    Idle = 0,
    Run = 1,
}

#[repr(C)]
#[derive(Block)]
pub struct Limits {
    #[ct_field(access = ro)]
    pub model: u16,
    #[ct_field(le = 100u8)]
    pub max_ratio: u8,
    pub mode: Mode,
}

// The Table derive finds each section's `addr` and `field` modules in a module
// named after its field.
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
pub struct Regs {
    pub config: config::Config,
}

fn main() {
    let regs = RegsCell::new();
    let a = addr::config::limits::MAX_RATIO;
    let f = field::config::limits::MAX_RATIO;

    regs.write(a, &[80]).unwrap();
    assert_eq!(regs.get(f), 80);
    let too_big = regs.write(a, &[200]);
    assert_eq!(
        too_big,
        Err(Error::ValidationError(ValidationKind::Compare))
    );
    let read_only = regs.write(addr::config::limits::MODEL, &[1, 0]);
    assert_eq!(read_only, Err(Error::AccessError));

    // Staged writes are checked now and stored later, together.
    let mut staged = StagedWrites::<RegsCell>::new();
    regs.stage(a, &[60], &mut staged).unwrap();
    regs.stage(addr::config::limits::MODE, &[Mode::Run as u8], &mut staged)
        .unwrap();
    assert_eq!(regs.get(f), 80);
    regs.commit_staged(&mut staged);
    let mut bytes = [0u8; 2];
    regs.read(a, &mut bytes).unwrap();
    assert_eq!(bytes, [60, 1]);
    assert_eq!(regs.get(field::config::limits::MODE), Mode::Run);
    println!("max_ratio = 60, mode = Run");
}
