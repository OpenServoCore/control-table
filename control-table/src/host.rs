//! The host side of a table, with the `host` feature: export a table's
//! descriptors to JSON, read them back, and code values by field kind.
//!
//! [`Descriptor`] is an owned copy of a table's [`FieldDesc`] list and its
//! size. It derives `Serialize` and `Deserialize`, so it works with JSON
//! and with any other serde format. [`to_json`] gives the JSON text I use
//! for a checked-in file, and [`check_file`] tells a test when that file is
//! out of date.
//!
//! On the reading side, [`Descriptor::parse`] reads the JSON back and
//! [`Descriptor::field`] finds a field by name. [`decode`] turns the bytes
//! of a field into a [`Value`], and [`encode`] turns a [`Value`] into the
//! bytes to write.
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
//! let json = host::to_json(&Descriptor::new(&Regs::FIELDS, size_of::<Regs>()))?;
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

use crate::descriptor::{FieldDesc, FieldKind};

/// The descriptors of one table, with owned strings.
///
/// The JSON form is an object with `table_size` and `fields`. A device that
/// wants more in its file, like a model name or a firmware version, can put
/// `table_size` and `fields` in its own struct next to its own keys.
/// [`parse`](Self::parse) skips keys it does not know, so that file still
/// reads as a `Descriptor`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Descriptor {
    /// Size of the register map in bytes.
    pub table_size: usize,
    /// Every field that is not skipped, in address order.
    pub fields: Vec<Field>,
}

/// One field of a table, as a host reads it from a descriptor file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Field {
    /// The field's name as written in the block struct.
    pub name: String,
    /// The field's address in the register map.
    pub addr: u16,
    /// Field width in bytes.
    pub width: u16,
    /// Whether the host can write the field.
    pub access: Access,
    /// The type of value the field holds.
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

/// Whether the host can write a field. The JSON spells it `"ro"` or `"rw"`.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Access {
    /// Read-only for the host.
    Ro,
    /// The host can read and write it.
    Rw,
}

/// The type of value a field holds, as in [`FieldKind`].
///
/// The JSON spells it in lowercase, `"uint"`, `"int"`, `"bool"`, `"enum"`,
/// `"flags"` or `"bytes"`.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// An unsigned integer, little-endian.
    Uint,
    /// A signed integer, little-endian two's complement.
    Int,
    /// One byte that is 0 or 1.
    Bool,
    /// One byte that is one of the field's [`variants`](Field::variants).
    Enum,
    /// A set of bits as wide as the field. The field's
    /// [`flags`](Field::flags) name them. The host reads and writes it as an
    /// unsigned integer.
    Flags,
    /// Raw bytes. Arrays and floats are `Bytes`.
    Bytes,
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
    /// The flag's name as written in the `bitflags!` block.
    pub name: String,
    /// The flag's bits. A composite flag has more than one bit set.
    pub mask: u32,
}

impl Descriptor {
    /// Builds the descriptor of a table from its `FIELDS` and its size.
    ///
    /// For a table struct `Regs`, call it as
    /// `Descriptor::new(&Regs::FIELDS, size_of::<Regs>())`. `FIELDS` is a
    /// constant of the table struct itself, so this takes it as an argument.
    pub fn new(fields: &[FieldDesc], table_size: usize) -> Self {
        Self {
            table_size,
            fields: fields.iter().map(Field::from).collect(),
        }
    }

    /// Reads a descriptor from JSON. Keys it does not know are skipped.
    pub fn parse(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }

    /// Returns the field with this name, or `None` when there is none.
    pub fn field(&self, name: &str) -> Option<&Field> {
        self.fields.iter().find(|f| f.name == name)
    }
}

impl Field {
    /// The address one past the field's last byte. It is a `u32`, so a
    /// field that ends at the top of the address range still fits.
    pub fn end(&self) -> u32 {
        u32::from(self.addr) + u32::from(self.width)
    }

    /// Returns the variant with this value, or `None` when the field has
    /// none with it.
    pub fn variant(&self, value: u8) -> Option<&Variant> {
        self.variants.iter().find(|v| v.value == value)
    }
}

impl From<&FieldDesc> for Field {
    fn from(d: &FieldDesc) -> Self {
        let mut variants = Vec::new();
        let mut flags = Vec::new();
        let kind = match d.kind {
            FieldKind::UInt => Kind::Uint,
            FieldKind::Int => Kind::Int,
            FieldKind::Bool => Kind::Bool,
            FieldKind::Bytes => Kind::Bytes,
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
/// Use it on a [`Descriptor`], or on your own struct that holds a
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
///
/// A [`Flags`](Kind::Flags) field holds a [`Uint`](Value::Uint).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    /// The value of a [`Uint`](Kind::Uint) or [`Flags`](Kind::Flags) field.
    Uint(u64),
    /// The value of an [`Int`](Kind::Int) field.
    Int(i64),
    /// The value of a [`Bool`](Kind::Bool) field.
    Bool(bool),
    /// The raw discriminant of an [`Enum`](Kind::Enum) field.
    /// [`Field::variant`] gives its name.
    Enum(u8),
    /// The bytes of a [`Bytes`](Kind::Bytes) field.
    Bytes(Vec<u8>),
}

/// Why [`decode`] or [`encode`] refused a value.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum CodecError {
    /// The field is read-only for the host.
    ReadOnly,
    /// The value's variant does not go with the field's kind.
    Kind,
    /// The field is an integer of a width other than 1, 2 or 4 bytes.
    Width(u16),
    /// The number of bytes does not fit the field.
    Length {
        /// The field's width.
        want: u16,
        /// The number of bytes given.
        got: usize,
    },
    /// The value does not fit in the field's width.
    Overflow,
}

impl fmt::Display for CodecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CodecError::ReadOnly => write!(f, "read-only"),
            CodecError::Kind => write!(f, "value does not match the field kind"),
            CodecError::Width(w) => write!(f, "unsupported scalar width {w}"),
            CodecError::Length { want, got } => write!(f, "wants {want} B, got {got}"),
            CodecError::Overflow => write!(f, "value overflows the field"),
        }
    }
}

impl std::error::Error for CodecError {}

/// Turns the bytes of a field, as read from the table, into a [`Value`].
///
/// An integer, enum or flags field needs at least `width` bytes, and extra
/// bytes are ignored. A `Bytes` field takes the bytes as they are.
pub fn decode(field: &Field, bytes: &[u8]) -> Result<Value, CodecError> {
    Ok(match field.kind {
        Kind::Uint | Kind::Flags => Value::Uint(scalar_le(field, bytes)?),
        Kind::Int => {
            let raw = scalar_le(field, bytes)?;
            Value::Int(match field.width {
                1 => raw as u8 as i8 as i64,
                2 => raw as u16 as i16 as i64,
                _ => raw as u32 as i32 as i64,
            })
        }
        Kind::Bool => Value::Bool(bytes.first().copied().unwrap_or(0) != 0),
        // Unsigned, so a discriminant past 127 does not sign-extend.
        Kind::Enum => {
            Value::Enum(u8::try_from(scalar_le(field, bytes)?).map_err(|_| CodecError::Overflow)?)
        }
        Kind::Bytes => Value::Bytes(bytes.to_vec()),
    })
}

/// Turns a [`Value`] into exactly `width` bytes to write to the field.
///
/// It checks that the field is writable, that the value goes with the
/// field's kind and that it fits the width. It does not check `min`, `max`,
/// enum variants or flag bits. The table runs its own rules on the write, and
/// its answer is the one that counts.
pub fn encode(field: &Field, value: &Value) -> Result<Vec<u8>, CodecError> {
    if field.access == Access::Ro {
        return Err(CodecError::ReadOnly);
    }
    match (field.kind, value) {
        (Kind::Uint | Kind::Flags, Value::Uint(v)) => write_uint(field, *v),
        (Kind::Int, Value::Int(v)) => {
            let (lo, hi) = match field.width {
                1 => (i8::MIN as i64, i8::MAX as i64),
                2 => (i16::MIN as i64, i16::MAX as i64),
                4 => (i32::MIN as i64, i32::MAX as i64),
                w => return Err(CodecError::Width(w)),
            };
            if *v < lo || *v > hi {
                return Err(CodecError::Overflow);
            }
            Ok(v.to_le_bytes()[..field.width as usize].to_vec())
        }
        (Kind::Bool, Value::Bool(on)) => Ok(std::vec![*on as u8]),
        (Kind::Enum, Value::Enum(v)) => write_uint(field, *v as u64),
        (Kind::Bytes, Value::Bytes(b)) => {
            if b.len() != field.width as usize {
                return Err(CodecError::Length {
                    want: field.width,
                    got: b.len(),
                });
            }
            Ok(b.clone())
        }
        _ => Err(CodecError::Kind),
    }
}

fn scalar_le(field: &Field, bytes: &[u8]) -> Result<u64, CodecError> {
    let w = field.width as usize;
    if !matches!(w, 1 | 2 | 4) {
        return Err(CodecError::Width(field.width));
    }
    if bytes.len() < w {
        return Err(CodecError::Length {
            want: field.width,
            got: bytes.len(),
        });
    }
    Ok(bytes[..w]
        .iter()
        .enumerate()
        .fold(0u64, |v, (i, &b)| v | ((b as u64) << (8 * i))))
}

fn write_uint(field: &Field, v: u64) -> Result<Vec<u8>, CodecError> {
    let max = match field.width {
        1 => u8::MAX as u64,
        2 => u16::MAX as u64,
        4 => u32::MAX as u64,
        w => return Err(CodecError::Width(w)),
    };
    if v > max {
        return Err(CodecError::Overflow);
    }
    Ok(v.to_le_bytes()[..field.width as usize].to_vec())
}

#[cfg(test)]
mod tests;
