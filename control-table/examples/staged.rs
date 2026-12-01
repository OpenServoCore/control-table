// Staged writes: each message stages its writes, a bad write backs the whole
// message out with a snapshot, and a commit stores everything at once.
//
// cargo run --example staged

use control_table::{Block, Error, RegisterFile, StagedWrites, Table};

#[repr(C)]
#[derive(Block)]
pub struct Goal {
    #[ct_field(within = (-1000i16, 1000i16))]
    pub position: i16,
    #[ct_field(le = 200u8)]
    pub speed: u8,
    pub enabled: bool,
}

mod control {
    use super::Goal;
    use control_table::Section;

    #[repr(C)]
    #[derive(Section)]
    #[ct_section(base = 0, size = 4)]
    pub struct Control {
        pub goal: Goal,
    }
}

#[repr(C)]
#[derive(Table)]
#[ct_table(size = 4)]
pub struct Regs {
    pub control: control::Control,
}

use addr::control::goal::{ENABLED, POSITION, SPEED};

/// Stages every write of one message, or none of them.
fn stage_message(
    regs: &RegsCell,
    staged: &mut StagedWrites,
    writes: &[(u16, &[u8])],
) -> Result<(), Error> {
    let snap = staged.snapshot();
    for &(addr, bytes) in writes {
        if let Err(e) = regs.stage(addr, bytes, staged) {
            staged.revert_to(&snap);
            return Err(e);
        }
    }
    Ok(())
}

fn main() {
    let regs = RegsCell::new();
    let mut staged = StagedWrites::new();

    // A good message: both writes are staged, nothing is stored yet.
    let ok = stage_message(
        &regs,
        &mut staged,
        &[(POSITION, &500i16.to_le_bytes()), (SPEED, &[100])],
    );
    println!("message 1: {ok:?}");
    assert_eq!(regs.read(SPEED, 1).unwrap(), &[0]);

    // A bad message: the speed is over its limit, so the position write that
    // came before it is backed out too.
    let bad = stage_message(
        &regs,
        &mut staged,
        &[(POSITION, &(-200i16).to_le_bytes()), (SPEED, &[250])],
    );
    println!("message 2: {bad:?}");
    assert!(bad.is_err());

    let ok = stage_message(&regs, &mut staged, &[(ENABLED, &[1])]);
    println!("message 3: {ok:?}");

    for (addr, bytes) in staged.iter_all() {
        println!("staged {bytes:?} at {addr}");
    }

    regs.commit_staged(&mut staged);
    let position = i16::from_le_bytes(regs.read(POSITION, 2).unwrap().try_into().unwrap());
    println!(
        "after commit: position {position}, speed {}, enabled {}",
        regs.read(SPEED, 1).unwrap()[0],
        regs.read(ENABLED, 1).unwrap()[0],
    );
    assert_eq!(position, 500);
}
