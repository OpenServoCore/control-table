//! The host side of a table, with the `host` feature: export a table's
//! descriptors to JSON, read them back, and code values by field kind.
//!
//! [`Descriptor`] is an owned copy of a table's [`FieldDesc`] list and its
//! size. It derives `Serialize` and `Deserialize`, so it works with JSON
//! and with any other serde format. [`to_json`] gives the JSON text for a
//! checked-in file, and [`check_file`] tells a test when that file is
//! out of date.
//!
//! On the reading side, [`Descriptor::parse`] reads the JSON back and
//! [`Descriptor::field`] finds a field by name. [`decode`] turns the bytes
//! of a field into a [`Value`], and [`encode`] turns a [`Value`] into the
//! bytes to write. An array field is a [`Value::Array`] of its elements.
//!
//! ```
//! # use control_table::{Block, Table};
//! use control_table::host::{self, Descriptor, Value};
//! # #[repr(C)]
//! # #[derive(Block)]
//! # pub struct Limits {
//! #     #[ct_field(access = ro)]
//! #     pub model: u16,
//! #     #[ct_field(le = 100u8)]
//! #     pub max_ratio: u8,
//! #     pub enabled: bool,
//! # }
//! # mod config {
//! #     use super::Limits;
//! #     use control_table::Section;
//! #     #[repr(C)]
//! #     #[derive(Section)]
//! #     #[ct_section(base = 0, size = 4)]
//! #     pub struct Config {
//! #         pub limits: Limits,
//! #     }
//! # }
//! # #[repr(C)]
//! # #[derive(Table)]
//! # #[ct_table(size = 4)]
//! # pub struct Regs {
//! #     pub config: config::Config,
//! # }
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let json = host::to_json(&Descriptor::of::<RegsCell>())?;
//!
//! let regs = Descriptor::parse(&json)?;
//! let ratio = regs.field("max_ratio").unwrap();
//! assert_eq!((ratio.addr, ratio.max), (2, Some(100)));
//! assert_eq!(host::encode(ratio, &Value::Uint(80))?, [80]);
//! assert_eq!(host::decode(ratio, &[80])?, Value::Uint(80));
//! # Ok(())
//! # }
//! ```

use std::borrow::ToOwned;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::string::String;
use std::vec::Vec;

use serde::{Deserialize, Serialize};

use crate::RegisterMap;
use crate::descriptor::{FieldDesc, FieldKind};

/// The descriptors of one table, with owned strings.
///
/// The JSON form is an object with `table_size` and `fields`. A device that
/// wants more in its file, like a model name or a firmware version, can put
/// `table_size` and `fields` in its own struct next to its own keys.
/// [`parse`](Self::parse) skips keys it does not know, so that file still
/// reads as a `Descriptor`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Descriptor {
    /// Size of the register map in bytes.
    pub table_size: usize,
    /// Every field that is not skipped, in address order.
    pub fields: Vec<FieldInfo>,
}

/// One field of a table, as a host reads it from a descriptor file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct FieldInfo {
    /// The field's name as written in the block struct.
    pub name: String,
    /// The field's address in the register map.
    pub addr: u16,
    /// Size of the whole field in bytes. For an array that is all of its
    /// elements together.
    pub width: u16,
    /// Number of elements. It is 1 for a field that is not an array, and the
    /// JSON leaves it out then.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub count: u16,
    /// Whether the host can write the field.
    pub access: Access,
    /// The type of value the field holds, or of one element of an array.
    pub kind: Kind,
    /// The smallest value the compare rules allow, inclusive. The JSON leaves
    /// it out when there is none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<i64>,
    /// The largest value the compare rules allow, inclusive. The JSON leaves
    /// it out when there is none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<i64>,
    /// The variants of an [`Enum`](Kind::Enum) field. It is empty for any
    /// other kind, and the JSON leaves it out then.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub variants: Vec<Variant>,
    /// The named flags of a [`Flags`](Kind::Flags) field. It is empty for any
    /// other kind, and the JSON leaves it out then.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub flags: Vec<Flag>,
}

fn one() -> u16 {
    1
}

fn is_one(count: &u16) -> bool {
    *count == 1
}

/// Whether the host can write a field. The JSON spells it `"ro"` or `"rw"`.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Access {
    /// Read-only for the host.
    Ro,
    /// The host can read and write it.
    Rw,
}

/// The type of value a field holds, as in [`FieldKind`]. For an array it is
/// the type of one element.
///
/// The JSON spells it in lowercase, `"uint"`, `"int"`, `"float"`, `"bool"`,
/// `"enum"` or `"flags"`.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum Kind {
    /// An unsigned integer, little-endian.
    Uint,
    /// A signed integer, little-endian two's complement.
    Int,
    /// An IEEE 754 float, little-endian, of 4 or 8 bytes.
    Float,
    /// One byte that is 0 or 1.
    Bool,
    /// One byte that is one of the field's [`variants`](FieldInfo::variants).
    Enum,
    /// A set of bits. The field's [`flags`](FieldInfo::flags) name them. The
    /// host reads and writes it as an unsigned integer.
    Flags,
}

/// One variant of an enum field, its name and its value.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Variant {
    /// The variant's name as written in the source.
    pub name: String,
    /// The variant's discriminant. The `Enum` derive needs `#[repr(u8)]`, so
    /// it fits a `u8`.
    pub value: u8,
}

/// One named flag of a flags field, its name and its bits.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Flag {
    /// The flag's name as written in `bitflags!`.
    pub name: String,
    /// The flag's bits. A composite flag has more than one bit set.
    pub mask: u32,
}

impl Descriptor {
    /// Builds the descriptor of a table from its cell type.
    ///
    /// For a table struct `Regs`, call it as `Descriptor::of::<RegsCell>()`.
    pub fn of<M: RegisterMap + ?Sized>() -> Self {
        Self::new(M::FIELDS, M::SIZE)
    }

    /// Builds a descriptor from a list of fields and a table size.
    ///
    /// [`of`](Self::of) does this for a whole table. Use this one for a part
    /// of a table, or for a list that was changed on the way.
    pub fn new(fields: &[FieldDesc], table_size: usize) -> Self {
        Self {
            table_size,
            fields: fields.iter().map(FieldInfo::from).collect(),
        }
    }

    /// Reads a descriptor from JSON. Keys it does not know are skipped.
    pub fn parse(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }

    /// Returns the field with this name, or `None` when there is none.
    pub fn field(&self, name: &str) -> Option<&FieldInfo> {
        self.fields.iter().find(|f| f.name == name)
    }
}

impl FieldInfo {
    /// The address one past the field's last byte. It is a `u32`, so a
    /// field that ends at the top of the address range still fits.
    pub fn end(&self) -> u32 {
        u32::from(self.addr) + u32::from(self.width)
    }

    /// Size of one element in bytes. For a field that is not an array it is
    /// the field's [`width`](Self::width).
    pub fn elem_width(&self) -> u16 {
        match self.count {
            0 => 0,
            n => self.width / n,
        }
    }

    /// Returns the variant with this value, or `None` when the field has
    /// none with it.
    pub fn variant(&self, value: u8) -> Option<&Variant> {
        self.variants.iter().find(|v| v.value == value)
    }
}

impl From<&FieldDesc> for FieldInfo {
    fn from(d: &FieldDesc) -> Self {
        let mut variants = Vec::new();
        let mut flags = Vec::new();
        let kind = match d.kind {
            FieldKind::Uint => Kind::Uint,
            FieldKind::Int => Kind::Int,
            FieldKind::Float => Kind::Float,
            FieldKind::Bool => Kind::Bool,
            FieldKind::Enum(vs) => {
                variants = vs
                    .iter()
                    .map(|v| Variant {
                        name: v.name.to_owned(),
                        value: v.value,
                    })
                    .collect();
                Kind::Enum
            }
            FieldKind::Flags(fs) => {
                flags = fs
                    .iter()
                    .map(|f| Flag {
                        name: f.name.to_owned(),
                        mask: f.mask,
                    })
                    .collect();
                Kind::Flags
            }
        };
        Self {
            name: d.name.to_owned(),
            addr: d.addr,
            width: d.width,
            count: d.count,
            access: if d.writable { Access::Rw } else { Access::Ro },
            kind,
            min: d.min.map(i64::from),
            max: d.max.map(i64::from),
            variants,
            flags,
        }
    }
}

/// Renders any serializable value as pretty JSON with two-space indents and a
/// newline at the end.
///
/// It works on a [`Descriptor`], or on a larger struct that holds a
/// descriptor's `table_size` and `fields`. The output is stable for the same
/// input, so a checked-in file shows a clean diff when the table changes.
pub fn to_json<T: Serialize + ?Sized>(value: &T) -> Result<String, serde_json::Error> {
    let mut json = serde_json::to_string_pretty(value)?;
    json.push('\n');
    Ok(json)
}

/// Checks that the file at `path` holds exactly `json`.
///
/// It is for a test that keeps a checked-in descriptor file in step with the
/// table. Pass the fresh output of [`to_json`], and the test fails with the
/// first line that differs when someone changes the table and forgets to
/// regenerate the file.
pub fn check_file(path: impl AsRef<Path>, json: &str) -> Result<(), CheckError> {
    let path = path.as_ref();
    let on_disk = std::fs::read_to_string(path).map_err(|error| CheckError::Read {
        path: path.to_path_buf(),
        error,
    })?;
    if on_disk == json {
        return Ok(());
    }
    let same = on_disk
        .split('\n')
        .zip(json.split('\n'))
        .take_while(|(old, new)| old == new)
        .count();
    Err(CheckError::Differs {
        path: path.to_path_buf(),
        line: same + 1,
    })
}

/// Why [`check_file`] failed.
#[derive(Debug)]
#[non_exhaustive]
pub enum CheckError {
    /// The file could not be read.
    Read {
        /// The file.
        path: PathBuf,
        /// The error from reading it.
        error: io::Error,
    },
    /// The file is there but does not match the fresh export.
    Differs {
        /// The file.
        path: PathBuf,
        /// The first line that differs, counting from 1.
        line: usize,
    },
}

impl fmt::Display for CheckError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CheckError::Read { path, error } => {
                write!(f, "cannot read {}: {error}", path.display())
            }
            CheckError::Differs { path, line } => write!(
                f,
                "{} does not match the table, the first difference is on line {line}, \
                 so regenerate the file",
                path.display()
            ),
        }
    }
}

impl std::error::Error for CheckError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            CheckError::Read { error, .. } => Some(error),
            CheckError::Differs { .. } => None,
        }
    }
}

/// A field's value, with the variant that goes with the field's [`Kind`].
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Value {
    /// The value of a [`Uint`](Kind::Uint) or [`Flags`](Kind::Flags) field.
    Uint(u64),
    /// The value of an [`Int`](Kind::Int) field.
    Int(i64),
    /// The value of a [`Float`](Kind::Float) field. A 4-byte field holds an
    /// `f32`, which every `f64` here came from or is rounded to.
    Float(f64),
    /// The value of a [`Bool`](Kind::Bool) field.
    Bool(bool),
    /// The raw discriminant of an [`Enum`](Kind::Enum) field.
    /// [`FieldInfo::variant`] gives its name.
    Enum(u8),
    /// The elements of an array field, each a value of the field's kind.
    Array(Vec<Value>),
}

/// Why [`decode`] or [`encode`] refused a value.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum CodecError {
    /// The field is read-only for the host.
    ReadOnly,
    /// The value's variant does not go with the field's kind, or an array
    /// value was given for a field that is not an array, or the other way
    /// around.
    Kind,
    /// The field's kind has no value of this many bytes. An integer is 1, 2,
    /// 4 or 8 bytes, a float 4 or 8, and a `bool` or an enum 1.
    Width(u16),
    /// The number of bytes is not the field's width.
    Length {
        /// The field's width.
        want: u16,
        /// The number of bytes given.
        got: usize,
    },
    /// The number of elements is not the array field's count.
    Count {
        /// The field's count.
        want: u16,
        /// The number of elements given.
        got: usize,
    },
    /// The value does not fit in the field's width.
    Overflow,
}

impl fmt::Display for CodecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CodecError::ReadOnly => write!(f, "the field is read-only"),
            CodecError::Kind => write!(f, "the value does not match the field's kind"),
            CodecError::Width(w) => write!(f, "the field's kind has no value of {w} bytes"),
            CodecError::Length { want, got } => {
                write!(f, "the field is {want} bytes, got {got}")
            }
            CodecError::Count { want, got } => {
                write!(f, "the field has {want} elements, got {got}")
            }
            CodecError::Overflow => write!(f, "the value does not fit in the field"),
        }
    }
}

impl std::error::Error for CodecError {}

/// Turns the bytes of a field, as read from the table, into a [`Value`].
///
/// `bytes` is the whole field, exactly [`width`](FieldInfo::width) bytes. An
/// array field gives a [`Value::Array`] with one value per element.
pub fn decode(field: &FieldInfo, bytes: &[u8]) -> Result<Value, CodecError> {
    if bytes.len() != usize::from(field.width) {
        return Err(CodecError::Length {
            want: field.width,
            got: bytes.len(),
        });
    }
    let w = field.elem_width();
    if field.count == 1 {
        return decode_one(field.kind, w, bytes);
    }
    if w == 0 {
        return Err(CodecError::Width(w));
    }
    bytes
        .chunks(usize::from(w))
        .map(|elem| decode_one(field.kind, w, elem))
        .collect::<Result<_, _>>()
        .map(Value::Array)
}

/// Turns a [`Value`] into the bytes to write to the field, exactly
/// [`width`](FieldInfo::width) of them.
///
/// It checks that the field is writable, that the value goes with the
/// field's kind and that it fits the width. An array field takes a
/// [`Value::Array`] with one value per element. It does not check `min`,
/// `max`, enum variants or flag bits. The table runs its own rules on the
/// write, and its answer is the one that counts.
pub fn encode(field: &FieldInfo, value: &Value) -> Result<Vec<u8>, CodecError> {
    if field.access == Access::Ro {
        return Err(CodecError::ReadOnly);
    }
    let w = field.elem_width();
    match (field.count, value) {
        (1, Value::Array(_)) => Err(CodecError::Kind),
        (1, one) => encode_one(field.kind, w, one),
        (count, Value::Array(elems)) => {
            if elems.len() != usize::from(count) {
                return Err(CodecError::Count {
                    want: count,
                    got: elems.len(),
                });
            }
            let mut out = Vec::with_capacity(usize::from(field.width));
            for elem in elems {
                out.extend(encode_one(field.kind, w, elem)?);
            }
            Ok(out)
        }
        _ => Err(CodecError::Kind),
    }
}

// One element: `bytes` is exactly `w` bytes.
fn decode_one(kind: Kind, w: u16, bytes: &[u8]) -> Result<Value, CodecError> {
    let mut le = [0u8; 8];
    match le.get_mut(..bytes.len()) {
        Some(low) => low.copy_from_slice(bytes),
        None => return Err(CodecError::Width(w)),
    }
    let raw = u64::from_le_bytes(le);
    Ok(match (kind, w) {
        (Kind::Uint | Kind::Flags, 1 | 2 | 4 | 8) => Value::Uint(raw),
        (Kind::Int, 1) => Value::Int(raw as u8 as i8 as i64),
        (Kind::Int, 2) => Value::Int(raw as u16 as i16 as i64),
        (Kind::Int, 4) => Value::Int(raw as u32 as i32 as i64),
        (Kind::Int, 8) => Value::Int(raw as i64),
        (Kind::Float, 4) => Value::Float(f32::from_bits(raw as u32).into()),
        (Kind::Float, 8) => Value::Float(f64::from_bits(raw)),
        (Kind::Bool, 1) => Value::Bool(raw != 0),
        (Kind::Enum, 1) => Value::Enum(raw as u8),
        _ => return Err(CodecError::Width(w)),
    })
}

fn encode_one(kind: Kind, w: u16, value: &Value) -> Result<Vec<u8>, CodecError> {
    let n = usize::from(w);
    let low = |le: [u8; 8]| Ok(le[..n].to_vec());
    match (kind, value, w) {
        (Kind::Uint | Kind::Flags, Value::Uint(v), 1 | 2 | 4 | 8) => {
            if w < 8 && *v >> (8 * w) != 0 {
                return Err(CodecError::Overflow);
            }
            low(v.to_le_bytes())
        }
        (Kind::Int, Value::Int(v), 1 | 2 | 4 | 8) => {
            let spare = 64 - 8 * u32::from(w);
            if (*v << spare) >> spare != *v {
                return Err(CodecError::Overflow);
            }
            low(v.to_le_bytes())
        }
        (Kind::Float, Value::Float(v), 4) => {
            let narrow = *v as f32;
            if v.is_finite() && !narrow.is_finite() {
                return Err(CodecError::Overflow);
            }
            Ok(narrow.to_le_bytes().to_vec())
        }
        (Kind::Float, Value::Float(v), 8) => Ok(v.to_le_bytes().to_vec()),
        (Kind::Bool, Value::Bool(on), 1) => Ok(std::vec![u8::from(*on)]),
        (Kind::Enum, Value::Enum(v), 1) => Ok(std::vec![*v]),
        (
            Kind::Uint | Kind::Flags | Kind::Int | Kind::Float | Kind::Bool | Kind::Enum,
            Value::Array(_),
            _,
        ) => Err(CodecError::Kind),
        (Kind::Uint | Kind::Flags, Value::Uint(_), _)
        | (Kind::Int, Value::Int(_), _)
        | (Kind::Float, Value::Float(_), _)
        | (Kind::Bool, Value::Bool(_), _)
        | (Kind::Enum, Value::Enum(_), _) => Err(CodecError::Width(w)),
        _ => Err(CodecError::Kind),
    }
}

#[cfg(test)]
mod tests;
