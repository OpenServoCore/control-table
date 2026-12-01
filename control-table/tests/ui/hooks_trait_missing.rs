// A hooks value that lacks the hook trait of one block in the table.
use control_table::{Block, Table};

pub trait DriveHooks {
    fn on_target(&mut self, target: u16);
}

#[repr(C)]
#[derive(Block)]
#[ct_block(hooks = DriveHooks)]
pub struct Drive {
    #[ct_field(hook = on_target)]
    pub target: u16,
}

mod control {
    use super::Drive;
    use control_table::Section;

    #[repr(C)]
    #[derive(Section)]
    #[ct_section(base = 0, size = 2)]
    pub struct Control {
        pub drive: Drive,
    }
}

#[repr(C)]
#[derive(Table)]
#[ct_table(size = 2)]
pub struct Regs {
    pub control: control::Control,
}

struct NoHooks;

fn main() {
    let regs = RegsCell::new();
    regs.run_hooks(0, 2, &mut NoHooks);
}
