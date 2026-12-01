// Write hooks: the firmware learns which fields a host write changed, with
// their new values.
//
// cargo run --example hooks

use control_table::{Block, Enum, RegionStorage, RegisterFile, Table};

#[repr(u8)]
#[derive(Copy, Clone, Debug, Enum)]
pub enum Mode {
    Idle = 0,
    Run = 1,
}

/// What the firmware does when the host changes a hooked field.
pub trait Hooks {
    fn on_mode(&mut self, mode: Mode);
    fn on_target(&mut self, target: u16);
}

#[repr(C)]
#[derive(Block)]
#[ct_block(hooks = Hooks)]
pub struct Drive {
    #[ct_field(hook = on_target)]
    pub target: u16,
    #[ct_field(hook = on_mode)]
    pub mode: Mode,
    // No hook: writing it calls nothing.
    pub spare: u8,
}

mod control {
    use super::Drive;
    use control_table::Section;

    #[repr(C)]
    #[derive(Section)]
    #[ct_section(base = 0, size = 4, hooks = super::Hooks)]
    pub struct Control {
        pub drive: Drive,
    }
}

#[repr(C)]
#[derive(Table)]
#[ct_table(size = 4, hooks = Hooks)]
pub struct Regs {
    pub control: control::Control,
}

struct Firmware;

impl Hooks for Firmware {
    fn on_mode(&mut self, mode: Mode) {
        println!("  mode is now {mode:?}");
    }

    fn on_target(&mut self, target: u16) {
        println!("  target is now {target}");
    }
}

static REGS: RegsCell = RegsCell::new();

/// What a bus handler does with one host write.
fn host_write(addr: u16, bytes: &[u8]) {
    println!("write {bytes:?} at {addr}");
    match REGS.write(addr, bytes) {
        Ok(()) => {
            let mut fw = Firmware;
            REGS.with(|t| t.dispatch_events(addr, bytes.len() as u16, &mut fw));
        }
        Err(e) => println!("  refused: {e:?}"),
    }
}

fn main() {
    use addr::control::drive::{MODE, SPARE, TARGET};

    host_write(TARGET, &1500u16.to_le_bytes());
    host_write(MODE, &[Mode::Run as u8]);
    // One write that covers all three fields calls both hooks.
    host_write(TARGET, &[0x10, 0x00, 0x00, 0x07]);
    host_write(SPARE, &[9]);
    host_write(MODE, &[7]);
}
