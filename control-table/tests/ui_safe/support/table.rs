// The tables every shared-access test and compile-fail case uses, pulled in
// with `include!`. `Regs` holds one field of each kind; `other::Other` is a
// second table type for the cases that mix two tables.

#[repr(u8)]
#[derive(Copy, Clone, PartialEq, Debug, control_table::Enum)]
pub enum Mode {
    Idle = 0,
    Run = 1,
}

pub trait Hooks {
    fn on_spare(&mut self, v: u8);
}

#[repr(C)]
#[derive(control_table::Block)]
#[ct_block(hooks = Hooks)]
pub struct Limits {
    #[ct_field(access = ro)]
    pub model: u16,
    #[ct_field(le = 100u8)]
    pub max_ratio: u8,
    pub mode: Mode,
    pub enabled: bool,
    #[ct_field(hook = on_spare)]
    pub spare: u8,
    pub trim: i16,
    pub count: u32,
    pub level: f32,
    pub points: [u16; 4],
}

pub mod config {
    use super::Limits;

    #[repr(C)]
    #[derive(control_table::Section)]
    #[ct_section(base = 0, size = 24, hooks = super::Hooks)]
    pub struct Config {
        pub limits: Limits,
    }
}

#[repr(C)]
#[derive(control_table::Table)]
#[ct_table(size = 24, hooks = Hooks)]
pub struct Regs {
    pub config: config::Config,
}

pub static REGS: RegsCell = RegsCell::new();

pub mod other {
    #[repr(C)]
    #[derive(control_table::Block)]
    pub struct Flags {
        pub a: u8,
        pub b: u8,
        pub c: u16,
    }

    pub mod aux {
        use super::Flags;

        #[repr(C)]
        #[derive(control_table::Section)]
        #[ct_section(base = 0, size = 4)]
        pub struct Aux {
            pub flags: Flags,
        }
    }

    #[repr(C)]
    #[derive(control_table::Table)]
    #[ct_table(size = 4)]
    pub struct Other {
        pub aux: aux::Aux,
    }

    pub static OTHER: OtherCell = OtherCell::new();
}
