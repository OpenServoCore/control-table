//! The host side on a table with every field kind: the exported JSON, the
//! round trip through the reader, and a device file that wraps the field
//! list in its own header.

use control_table::host::{self, Descriptor, FieldInfo, Kind, Value};
use control_table::{Block, Enum, Flags, RegisterFile, Table};
use serde::{Deserialize, Serialize};

#[repr(u8)]
#[derive(Copy, Clone, PartialEq, Debug, Enum)]
pub enum Mode {
    Idle = 0,
    Run = 3,
}

#[derive(Copy, Clone, PartialEq, Eq, Debug, Flags)]
pub struct Fault(u16);

bitflags::bitflags! {
    impl Fault: u16 {
        const OVER_CURRENT = 1 << 0;
        const STALL = 1 << 2;
        const MOTOR = Self::OVER_CURRENT.bits() | Self::STALL.bits();
    }
}

#[repr(C)]
#[derive(Block)]
pub struct Every {
    #[ct_field(access = ro)]
    pub model: u16,
    #[ct_field(within = (-500i16, 500i16))]
    pub offset: i16,
    pub enabled: bool,
    pub mode: Mode,
    pub fault_mask: Fault,
    pub points: [u16; 2],
    pub gain: f32,
    pub total: u64,
}

mod main_section {
    use super::Every;
    use control_table::Section;

    #[repr(C)]
    #[derive(Section)]
    #[ct_section(base = 0, size = 24)]
    pub struct Main {
        pub every: Every,
    }
}

#[repr(C)]
#[derive(Table)]
#[ct_table(size = 24)]
pub struct Regs {
    pub main_section: main_section::Main,
}

fn fresh() -> Descriptor {
    Descriptor::of::<RegsCell>()
}

const EXPORT: &str = r#"{
  "table_size": 24,
  "fields": [
    {
      "name": "model",
      "addr": 0,
      "width": 2,
      "access": "ro",
      "kind": "uint"
    },
    {
      "name": "offset",
      "addr": 2,
      "width": 2,
      "access": "rw",
      "kind": "int",
      "min": -500,
      "max": 500
    },
    {
      "name": "enabled",
      "addr": 4,
      "width": 1,
      "access": "rw",
      "kind": "bool"
    },
    {
      "name": "mode",
      "addr": 5,
      "width": 1,
      "access": "rw",
      "kind": "enum",
      "variants": [
        {
          "name": "Idle",
          "value": 0
        },
        {
          "name": "Run",
          "value": 3
        }
      ]
    },
    {
      "name": "fault_mask",
      "addr": 6,
      "width": 2,
      "access": "rw",
      "kind": "flags",
      "flags": [
        {
          "name": "OVER_CURRENT",
          "mask": 1
        },
        {
          "name": "STALL",
          "mask": 4
        },
        {
          "name": "MOTOR",
          "mask": 5
        }
      ]
    },
    {
      "name": "points",
      "addr": 8,
      "width": 4,
      "count": 2,
      "access": "rw",
      "kind": "uint"
    },
    {
      "name": "gain",
      "addr": 12,
      "width": 4,
      "access": "rw",
      "kind": "float"
    },
    {
      "name": "total",
      "addr": 16,
      "width": 8,
      "access": "rw",
      "kind": "uint"
    }
  ]
}
"#;

#[test]
fn export_writes_every_kind() {
    assert_eq!(host::to_json(&fresh()).unwrap(), EXPORT);
}

#[test]
fn a_descriptor_from_the_plain_table_is_the_same() {
    assert_eq!(Descriptor::new(Regs::FIELDS, size_of::<Regs>()), fresh());
}

#[test]
fn export_then_parse_is_equal() {
    let d = fresh();
    let back = Descriptor::parse(&host::to_json(&d).unwrap()).unwrap();
    assert_eq!(back, d);
    let kinds: Vec<Kind> = back.fields.iter().map(|f| f.kind).collect();
    assert_eq!(
        kinds,
        [
            Kind::Uint,
            Kind::Int,
            Kind::Bool,
            Kind::Enum,
            Kind::Flags,
            Kind::Uint,
            Kind::Float,
            Kind::Uint
        ]
    );
}

#[test]
fn reader_codes_each_kind_against_the_table() {
    let d = Descriptor::parse(EXPORT).unwrap();
    let regs = RegsCell::new();
    let cases = [
        ("offset", Value::Int(-20)),
        ("enabled", Value::Bool(true)),
        ("mode", Value::Enum(Mode::Run as u8)),
        ("fault_mask", Value::Uint(Fault::MOTOR.bits().into())),
        (
            "points",
            Value::Array(vec![Value::Uint(0x0201), Value::Uint(0x0403)]),
        ),
        ("gain", Value::Float(0.25)),
        ("total", Value::Uint(1 << 40)),
    ];
    for (name, value) in cases {
        let f = d.field(name).unwrap();
        let bytes = host::encode(f, &value).unwrap();
        regs.write(f.addr, &bytes).unwrap();
        let mut back = vec![0; f.width.into()];
        regs.read(f.addr, &mut back).unwrap();
        assert_eq!(host::decode(f, &back).unwrap(), value, "{name}");
    }
    assert_eq!(regs.get(field::main_section::every::OFFSET), -20);
    assert_eq!(regs.get(field::main_section::every::GAIN), 0.25);
    assert_eq!(
        regs.get(field::main_section::every::POINTS.at(1).unwrap()),
        0x0403
    );
    assert_eq!(
        regs.get(field::main_section::every::FAULT_MASK),
        Fault::MOTOR
    );
}

// A device file: its own header around the generic field list.
#[derive(Serialize, Deserialize)]
struct DeviceFile {
    format: u32,
    model: String,
    model_number: u16,
    firmware_major: u8,
    firmware_minor: u8,
    table_size: usize,
    fields: Vec<FieldInfo>,
}

#[test]
fn device_header_wraps_the_field_list() {
    let d = fresh();
    let file = DeviceFile {
        format: 2,
        model: "demo".into(),
        model_number: 257,
        firmware_major: 0,
        firmware_minor: 2,
        table_size: d.table_size,
        fields: d.fields,
    };
    let json = host::to_json(&file).unwrap();
    let header = r#"{
  "format": 2,
  "model": "demo",
  "model_number": 257,
  "firmware_major": 0,
  "firmware_minor": 2,
"#;
    let want = format!("{header}{}", &EXPORT[2..]);
    assert_eq!(json, want);

    assert_eq!(Descriptor::parse(&json).unwrap(), fresh());
    let back: DeviceFile = serde_json::from_str(&json).unwrap();
    assert_eq!((back.model.as_str(), back.firmware_minor), ("demo", 2));
}

#[test]
fn check_file_passes_a_fresh_file_and_fails_a_stale_one() {
    let path = std::env::temp_dir().join(format!("control-table-host-{}.json", std::process::id()));
    std::fs::write(&path, EXPORT).unwrap();
    host::check_file(&path, &host::to_json(&fresh()).unwrap()).unwrap();

    std::fs::write(&path, EXPORT.replace("\"max\": 500", "\"max\": 400")).unwrap();
    let err = host::check_file(&path, &host::to_json(&fresh()).unwrap()).unwrap_err();
    std::fs::remove_file(&path).unwrap();
    assert!(matches!(err, host::CheckError::Differs { line: 18, .. }));
}
