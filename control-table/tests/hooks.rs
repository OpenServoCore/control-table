//! Write hooks across a table: only the block names its hook trait, blocks
//! in one table can name different traits, and `run_hooks` takes any value
//! that implements them all.

use control_table::{Block, RegisterFile, Table};

pub trait DriveHooks {
    fn on_target(&mut self, target: u16);
}

pub trait LedHooks {
    fn on_led(&mut self, on: bool);
}

#[repr(C)]
#[derive(Block)]
#[ct_block(hooks = DriveHooks)]
pub struct Drive {
    #[ct_field(hook = on_target)]
    pub target: u16,
    pub speed: u16,
}

// The trait named in place, with no `ct_block` attribute.
#[repr(C)]
#[derive(Block)]
pub struct Panel {
    #[ct_field(hook = LedHooks::on_led)]
    pub led: bool,
    pub spare: u8,
}

// A block with no hooks, in the same section.
#[repr(C)]
#[derive(Block)]
pub struct Quiet {
    pub level: u16,
}

mod control {
    use super::{Drive, Panel, Quiet};
    use control_table::Section;

    #[repr(C)]
    #[derive(Section)]
    #[ct_section(base = 0, size = 8)]
    pub struct Control {
        pub drive: Drive,
        pub panel: Panel,
        pub quiet: Quiet,
    }
}

#[repr(C)]
#[derive(Table)]
#[ct_table(size = 8)]
pub struct Regs {
    pub control: control::Control,
}

use addr::control as a;

#[derive(Default, PartialEq, Debug)]
struct Seen {
    target: Option<u16>,
    led: Option<bool>,
}

impl DriveHooks for Seen {
    fn on_target(&mut self, target: u16) {
        self.target = Some(target);
    }
}

impl LedHooks for Seen {
    fn on_led(&mut self, on: bool) {
        self.led = Some(on);
    }
}

fn seen(target: Option<u16>, led: Option<bool>) -> Seen {
    Seen { target, led }
}

#[test]
fn one_value_takes_the_hooks_of_blocks_with_different_traits() {
    let regs = RegsCell::new();
    regs.write(a::drive::TARGET, &[0x34, 0x12, 0, 0, 1])
        .unwrap();

    let mut all = Seen::default();
    regs.run_hooks(a::drive::TARGET, 5, &mut all);
    assert_eq!(all, seen(Some(0x1234), Some(true)));
}

#[test]
fn a_hook_runs_only_when_the_span_overlaps_its_field() {
    let regs = RegsCell::new();
    regs.write(a::drive::TARGET, &[7, 0]).unwrap();

    // The second byte of `target` alone still overlaps it.
    let mut part = Seen::default();
    regs.run_hooks(a::drive::TARGET + 1, 1, &mut part);
    assert_eq!(part, seen(Some(7), None));

    // `speed`, `spare` and `level` have no hook.
    let mut none = Seen::default();
    regs.run_hooks(a::drive::SPEED, 2, &mut none);
    regs.run_hooks(a::panel::SPARE, 3, &mut none);
    assert_eq!(none, Seen::default());

    // An empty span overlaps nothing.
    regs.run_hooks(a::drive::TARGET, 0, &mut none);
    assert_eq!(none, Seen::default());
}

#[test]
fn the_plain_table_runs_the_same_hooks() {
    let mut regs = Regs::new();
    regs.control.drive.target = 99;
    regs.control.panel.led = true;
    let mut all = Seen::default();
    regs.run_hooks(0, 8, &mut all);
    assert_eq!(all, seen(Some(99), Some(true)));
}

#[test]
fn a_trait_object_can_take_the_hooks() {
    trait Both: DriveHooks + LedHooks {}
    impl Both for Seen {}

    let regs = RegsCell::new();
    regs.set(field::control::panel::LED, true);
    let mut all = Seen::default();
    let hooks: &mut dyn Both = &mut all;
    regs.run_hooks(a::panel::LED, 1, hooks);
    assert_eq!(all, seen(None, Some(true)));
}
