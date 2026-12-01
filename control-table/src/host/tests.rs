use super::*;
use std::format;
use std::vec;

// A device's own header keys sit next to `table_size` and `fields`, and
// `parse` skips them.
const FILE: &str = r#"{
    "model": "demo", "firmware": "1.2", "table_size": 1024,
    "fields": [
        {"name": "id", "addr": 16, "width": 1, "access": "rw", "kind": "uint", "min": 1, "max": 249},
        {"name": "goal", "addr": 388, "width": 4, "access": "rw", "kind": "int"},
        {"name": "enable", "addr": 384, "width": 1, "access": "rw", "kind": "bool"},
        {"name": "mode", "addr": 385, "width": 1, "access": "rw", "kind": "enum",
         "variants": [{"name": "OpenLoop", "value": 0}, {"name": "Position", "value": 3}]},
        {"name": "points", "addr": 512, "width": 6, "count": 3, "access": "rw", "kind": "int"},
        {"name": "pos", "addr": 600, "width": 2, "access": "ro", "kind": "uint"},
        {"name": "fault_mask", "addr": 604, "width": 2, "access": "rw", "kind": "flags",
         "flags": [{"name": "OVER_CURRENT", "mask": 1}, {"name": "STALL", "mask": 4}]},
        {"name": "odd", "addr": 608, "width": 3, "access": "rw", "kind": "uint"},
        {"name": "total", "addr": 616, "width": 8, "access": "rw", "kind": "uint"},
        {"name": "drift", "addr": 624, "width": 8, "access": "rw", "kind": "int"},
        {"name": "gain", "addr": 632, "width": 4, "access": "rw", "kind": "float"},
        {"name": "scale", "addr": 640, "width": 8, "access": "rw", "kind": "float"},
        {"name": "modes", "addr": 648, "width": 2, "count": 2, "access": "rw", "kind": "enum",
         "variants": [{"name": "Off", "value": 0}, {"name": "On", "value": 1}]}
    ]
}"#;

fn file() -> Descriptor {
    Descriptor::parse(FILE).unwrap()
}

fn field(name: &str) -> FieldInfo {
    file().field(name).unwrap().clone()
}

#[test]
fn parse_reads_the_fields_and_skips_other_keys() {
    let d = file();
    assert_eq!(d.table_size, 1024);
    let id = d.field("id").unwrap();
    assert_eq!((id.addr, id.width, id.count, id.end()), (16, 1, 1, 17));
    assert_eq!((id.min, id.max), (Some(1), Some(249)));
    assert_eq!(id.access, Access::Rw);
    assert!(d.field("goal_pos").is_none());
    assert_eq!(
        d.field("mode").unwrap().variant(3).unwrap().name,
        "Position"
    );
    let mask = d.field("fault_mask").unwrap();
    assert_eq!(mask.kind, Kind::Flags);
    assert_eq!(
        mask.flags,
        [
            Flag {
                name: "OVER_CURRENT".into(),
                mask: 1
            },
            Flag {
                name: "STALL".into(),
                mask: 4
            },
        ]
    );
    let points = d.field("points").unwrap();
    assert_eq!((points.width, points.count, points.elem_width()), (6, 3, 2));
}

#[test]
fn parse_refuses_bad_json_and_an_unknown_kind() {
    assert!(Descriptor::parse("{").is_err());
    let unknown_kind = FILE.replacen("\"kind\": \"int\"", "\"kind\": \"complex\"", 1);
    assert!(Descriptor::parse(&unknown_kind).is_err());
}

#[test]
fn end_past_the_top_address_does_not_wrap() {
    let mut f = field("pos");
    f.addr = u16::MAX;
    assert_eq!(f.end(), 0x1_0001);
}

/// `encode` then `decode` gives the value back, and the bytes are
/// little-endian at the field's width.
fn round_trip(name: &str, value: Value, bytes: &[u8]) {
    let f = field(name);
    assert_eq!(encode(&f, &value).as_deref(), Ok(bytes), "{name}");
    assert_eq!(decode(&f, bytes), Ok(value), "{name}");
}

#[test]
fn each_kind_round_trips_at_each_width() {
    round_trip("id", Value::Uint(7), &[7]);
    round_trip(
        "total",
        Value::Uint(u64::MAX - 1),
        &[0xFE, 255, 255, 255, 255, 255, 255, 255],
    );
    round_trip("goal", Value::Int(-100_000), &(-100_000i32).to_le_bytes());
    round_trip("drift", Value::Int(i64::MIN), &i64::MIN.to_le_bytes());
    round_trip("enable", Value::Bool(true), &[1]);
    round_trip("mode", Value::Enum(200), &[200]);
    round_trip("fault_mask", Value::Uint(0x0105), &[0x05, 0x01]);
    round_trip("gain", Value::Float(1.5), &1.5f32.to_le_bytes());
    round_trip("scale", Value::Float(-0.1), &(-0.1f64).to_le_bytes());
}

#[test]
fn an_array_round_trips_element_by_element() {
    round_trip(
        "points",
        Value::Array(vec![Value::Int(-2), Value::Int(0), Value::Int(300)]),
        &[0xFE, 0xFF, 0, 0, 0x2C, 0x01],
    );
    round_trip(
        "modes",
        Value::Array(vec![Value::Enum(1), Value::Enum(0)]),
        &[1, 0],
    );
}

#[test]
fn a_value_that_does_not_fit_is_an_overflow() {
    assert_eq!(
        encode(&field("id"), &Value::Uint(256)),
        Err(CodecError::Overflow)
    );
    assert_eq!(
        encode(&field("fault_mask"), &Value::Uint(0x1_0000)),
        Err(CodecError::Overflow)
    );
    assert_eq!(
        encode(&field("goal"), &Value::Int(1 << 40)),
        Err(CodecError::Overflow)
    );
    assert_eq!(
        encode(&field("goal"), &Value::Int(i64::from(i32::MIN) - 1)),
        Err(CodecError::Overflow)
    );
    assert_eq!(
        encode(&field("gain"), &Value::Float(1e300)),
        Err(CodecError::Overflow)
    );
    // An element of an array is checked like a field of its own.
    let big = Value::Array(vec![Value::Int(0), Value::Int(40_000), Value::Int(0)]);
    assert_eq!(encode(&field("points"), &big), Err(CodecError::Overflow));
}

#[test]
fn a_value_of_another_kind_is_refused() {
    assert_eq!(encode(&field("id"), &Value::Int(7)), Err(CodecError::Kind));
    assert_eq!(
        encode(&field("fault_mask"), &Value::Enum(1)),
        Err(CodecError::Kind)
    );
    assert_eq!(
        encode(&field("gain"), &Value::Uint(1)),
        Err(CodecError::Kind)
    );
    // An array value on a plain field, and a plain value on an array field.
    assert_eq!(
        encode(&field("id"), &Value::Array(vec![Value::Uint(1)])),
        Err(CodecError::Kind)
    );
    assert_eq!(
        encode(&field("points"), &Value::Int(1)),
        Err(CodecError::Kind)
    );
    let mixed = Value::Array(vec![Value::Int(1), Value::Uint(2), Value::Int(3)]);
    assert_eq!(encode(&field("points"), &mixed), Err(CodecError::Kind));
}

#[test]
fn the_byte_count_and_the_element_count_are_exact() {
    assert_eq!(
        decode(&field("pos"), &[1]),
        Err(CodecError::Length { want: 2, got: 1 })
    );
    assert_eq!(
        decode(&field("pos"), &[1, 2, 3]),
        Err(CodecError::Length { want: 2, got: 3 })
    );
    assert_eq!(
        decode(&field("enable"), &[]),
        Err(CodecError::Length { want: 1, got: 0 })
    );
    let short = Value::Array(vec![Value::Int(1)]);
    assert_eq!(
        encode(&field("points"), &short),
        Err(CodecError::Count { want: 3, got: 1 })
    );
}

#[test]
fn a_read_only_field_decodes_and_does_not_encode() {
    let f = field("pos");
    assert_eq!(decode(&f, &[0xE8, 0x03]), Ok(Value::Uint(1000)));
    assert_eq!(encode(&f, &Value::Uint(0)), Err(CodecError::ReadOnly));
}

#[test]
fn a_width_the_kind_does_not_have_is_refused() {
    let f = field("odd");
    assert_eq!(decode(&f, &[1, 2, 3]), Err(CodecError::Width(3)));
    assert_eq!(encode(&f, &Value::Uint(1)), Err(CodecError::Width(3)));
    let mut wide_bool = field("enable");
    wide_bool.width = 2;
    assert_eq!(decode(&wide_bool, &[1, 0]), Err(CodecError::Width(2)));
}

#[test]
fn to_json_is_pretty_with_a_final_newline() {
    let d = Descriptor {
        table_size: 6,
        fields: vec![
            FieldInfo {
                name: "id".into(),
                addr: 0,
                width: 1,
                count: 1,
                access: Access::Rw,
                kind: Kind::Uint,
                min: Some(1),
                max: None,
                variants: Vec::new(),
                flags: Vec::new(),
            },
            FieldInfo {
                name: "points".into(),
                addr: 2,
                width: 4,
                count: 2,
                access: Access::Ro,
                kind: Kind::Int,
                min: None,
                max: None,
                variants: Vec::new(),
                flags: Vec::new(),
            },
        ],
    };
    let want = r#"{
  "table_size": 6,
  "fields": [
    {
      "name": "id",
      "addr": 0,
      "width": 1,
      "access": "rw",
      "kind": "uint",
      "min": 1
    },
    {
      "name": "points",
      "addr": 2,
      "width": 4,
      "count": 2,
      "access": "ro",
      "kind": "int"
    }
  ]
}
"#;
    assert_eq!(to_json(&d).unwrap(), want);
    assert_eq!(Descriptor::parse(want).unwrap(), d);
}

#[test]
fn check_file_names_the_first_line_that_differs() {
    let path =
        std::env::temp_dir().join(format!("control-table-check-{}.json", std::process::id()));
    std::fs::write(&path, "{\n  \"a\": 1\n}\n").unwrap();

    assert!(check_file(&path, "{\n  \"a\": 1\n}\n").is_ok());
    let err = check_file(&path, "{\n  \"a\": 2\n}\n").unwrap_err();
    assert!(matches!(err, CheckError::Differs { line: 2, .. }));
    assert!(
        format!("{err}").ends_with("the first difference is on line 2, so regenerate the file")
    );
    let err = check_file(&path, "{\n  \"a\": 1\n}").unwrap_err();
    assert!(matches!(err, CheckError::Differs { line: 4, .. }));
    let err = check_file(&path, "{\n  \"a\": 1\n}\n\n").unwrap_err();
    assert!(matches!(err, CheckError::Differs { line: 5, .. }));

    std::fs::remove_file(&path).unwrap();
    let err = check_file(&path, "").unwrap_err();
    assert!(matches!(err, CheckError::Read { .. }));
}
