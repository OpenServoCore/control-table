// The host side: export a table's descriptors as JSON, read the JSON back,
// find a field by name and code a value for it.
//
// cargo run --example export --features host

use control_table::host::{self, Descriptor, Value};
use control_table::{Block, Enum, Table};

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
    #[ct_field(within = (-500i16, 500i16))]
    pub offset: i16,
    pub enabled: bool,
    pub spare: u8,
}

mod config {
    use super::Limits;
    use control_table::Section;

    #[repr(C)]
    #[derive(Section)]
    #[ct_section(base = 0x0000, size = 8)]
    pub struct Config {
        pub limits: Limits,
    }
}

#[repr(C)]
#[derive(Table)]
#[ct_table(size = 8)]
pub struct Regs {
    pub config: config::Config,
}

fn main() {
    // This is the whole export. Write `json` to a file to check it in.
    let json = host::to_json(&Descriptor::new(&Regs::FIELDS, size_of::<Regs>())).unwrap();
    print!("{json}");

    let regs = Descriptor::parse(&json).unwrap();
    let offset = regs.field("offset").unwrap();
    assert_eq!(offset.addr, addr::config::limits::OFFSET);
    assert_eq!((offset.min, offset.max), (Some(-500), Some(500)));

    let bytes = host::encode(offset, &Value::Int(-20)).unwrap();
    assert_eq!(bytes, (-20i16).to_le_bytes());
    assert_eq!(host::decode(offset, &bytes).unwrap(), Value::Int(-20));

    let mode = regs.field("mode").unwrap();
    let Value::Enum(run) = host::decode(mode, &[1]).unwrap() else {
        unreachable!()
    };
    assert_eq!(mode.variant(run).unwrap().name, "Run");
}
