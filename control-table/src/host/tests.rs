use super::*;
use std::format;
use std::vec;

// A device's own header keys sit next to `table_size` and `fields`, and
// `parse` skips them.
const MINIMAL: &str = r#"{
    "format": 2, "model": "osc-servo", "class": "servo", "model_number": 257,
    "firmware_major": 0, "firmware_minor": 1, "table_size": 1024,
    "generator": "test",
    "fields": [
        {"name": "id", "addr": 16, "width": 1, "access": "rw", "kind": "uint", "min": 1, "max": 249},
        {"name": "goal_position", "addr": 388, "width": 4, "access": "rw", "kind": "int"},
        {"name": "torque_enable", "addr": 384, "width": 1, "access": "rw", "kind": "bool"},
        {"name": "mode", "addr": 385, "width": 1, "access": "rw", "kind": "enum",
         "variants": [{"name": "OpenLoop", "value": 0}, {"name": "Position", "value": 3}]},
        {"name": "profile_words", "addr": 512, "width": 4, "access": "rw", "kind": "bytes"},
        {"name": "pos", "addr": 600, "width": 2, "access": "ro", "kind": "uint"},
        {"name": "fault_mask", "addr": 604, "width": 2, "access": "rw", "kind": "flags",
         "flags": [{"name": "OVER_CURRENT", "mask": 1}, {"name": "STALL", "mask": 4}]},
        {"name": "odd", "addr": 608, "width": 3, "access": "rw", "kind": "uint"}
    ]
}"#;

fn minimal() -> Descriptor {
    Descriptor::parse(MINIMAL).unwrap()
}

#[test]
fn parses_format_2() {
    let d = minimal();
    assert_eq!(d.table_size, 1024);
    let id = d.field("id").unwrap();
    assert_eq!((id.addr, id.width, id.end()), (16, 1, 17));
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
}

#[test]
fn rejects_bad_json() {
    assert!(Descriptor::parse("{").is_err());
    let unknown_kind = MINIMAL.replacen("\"kind\": \"int\"", "\"kind\": \"float\"", 1);
    assert!(Descriptor::parse(&unknown_kind).is_err());
}

#[test]
fn end_past_the_top_address_does_not_wrap() {
    let mut f = minimal().field("pos").unwrap().clone();
    f.addr = u16::MAX;
    assert_eq!(f.end(), 0x1_0001);
}

#[test]
fn uint_round_trips() {
    let d = minimal();
    let f = d.field("pos").unwrap();
    assert_eq!(decode(f, &[0xE8, 0x03]).unwrap(), Value::Uint(1000));
    let f = d.field("id").unwrap();
    assert_eq!(encode(f, &Value::Uint(7)).unwrap(), vec![7]);
    assert_eq!(encode(f, &Value::Uint(256)), Err(CodecError::Overflow));
    assert_eq!(encode(f, &Value::Int(7)), Err(CodecError::Kind));
}

#[test]
fn int_round_trips_and_signs() {
    let d = minimal();
    let f = d.field("goal_position").unwrap();
    let bytes = encode(f, &Value::Int(-100000)).unwrap();
    assert_eq!(bytes, (-100000i32).to_le_bytes());
    assert_eq!(decode(f, &bytes).unwrap(), Value::Int(-100000));
    assert_eq!(encode(f, &Value::Int(1 << 40)), Err(CodecError::Overflow));
}

#[test]
fn bool_round_trips() {
    let d = minimal();
    let f = d.field("torque_enable").unwrap();
    assert_eq!(encode(f, &Value::Bool(true)).unwrap(), vec![1]);
    assert_eq!(decode(f, &[0]).unwrap(), Value::Bool(false));
}

#[test]
fn enum_round_trips_unsigned() {
    let d = minimal();
    let f = d.field("mode").unwrap();
    assert_eq!(encode(f, &Value::Enum(200)).unwrap(), vec![200]);
    assert_eq!(decode(f, &[200]).unwrap(), Value::Enum(200));
}

#[test]
fn flags_round_trip_as_uint() {
    let d = minimal();
    let f = d.field("fault_mask").unwrap();
    assert_eq!(encode(f, &Value::Uint(0x0105)).unwrap(), vec![0x05, 0x01]);
    assert_eq!(decode(f, &[0x05, 0x01]).unwrap(), Value::Uint(0x0105));
    assert_eq!(encode(f, &Value::Uint(0x1_0000)), Err(CodecError::Overflow));
    assert_eq!(encode(f, &Value::Enum(1)), Err(CodecError::Kind));
}

#[test]
fn bytes_round_trips_exact_length() {
    let d = minimal();
    let f = d.field("profile_words").unwrap();
    let v = Value::Bytes(vec![0xaa, 0xbb, 0, 0]);
    assert_eq!(encode(f, &v).unwrap(), vec![0xaa, 0xbb, 0, 0]);
    assert_eq!(decode(f, &[0xaa, 0xbb, 0, 0]).unwrap(), v);
    assert_eq!(
        encode(f, &Value::Bytes(vec![0xaa])),
        Err(CodecError::Length { want: 4, got: 1 })
    );
}

#[test]
fn ro_and_short_reads_reject() {
    let d = minimal();
    let f = d.field("pos").unwrap();
    assert_eq!(encode(f, &Value::Uint(0)), Err(CodecError::ReadOnly));
    assert_eq!(decode(f, &[1]), Err(CodecError::Length { want: 2, got: 1 }));
}

#[test]
fn integer_of_odd_width_rejects() {
    let d = minimal();
    let f = d.field("odd").unwrap();
    assert_eq!(decode(f, &[1, 2, 3]), Err(CodecError::Width(3)));
    assert_eq!(encode(f, &Value::Uint(1)), Err(CodecError::Width(3)));
}

#[test]
fn to_json_is_pretty_with_a_final_newline() {
    let d = Descriptor {
        table_size: 2,
        fields: vec![Field {
            name: "id".into(),
            addr: 0,
            width: 1,
            access: Access::Rw,
            kind: Kind::Uint,
            min: Some(1),
            max: None,
            variants: Vec::new(),
            flags: Vec::new(),
        }],
    };
    let want = r#"{
  "table_size": 2,
  "fields": [
    {
      "name": "id",
      "addr": 0,
      "width": 1,
      "access": "rw",
      "kind": "uint",
      "min": 1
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
