//! Field descriptors for a host tool.
//!
//! The derives build a [`FieldDesc`] for every field that is not skipped. A
//! table's `FIELDS` constant lists them all with their table addresses, in
//! address order. A host tool can walk it to print a register list or to
//! generate a client.
//!
//! ```
//! # use control_table::{Block, Table};
//! use control_table::{FieldDesc, FieldKind};
//! # #[repr(C)]
//! # #[derive(Block)]
//! # pub struct Limits {
//! #     #[ct_field(access = ro)]
//! #     pub model: u16,
//! #     #[ct_field(ge = 10u8, le = 100u8)]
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
//! # fn main() {
//! let ratio: &FieldDesc = &Regs::FIELDS[1];
//! assert_eq!(ratio.name, "max_ratio");
//! assert_eq!(ratio.addr, addr::config::limits::MAX_RATIO);
//! assert_eq!((ratio.width, ratio.count, ratio.writable), (1, 1, true));
//! assert_eq!(ratio.kind, FieldKind::Uint);
//! assert_eq!((ratio.min, ratio.max), (Some(10), Some(100)));
//! assert_eq!(Regs::FIELDS[2].kind, FieldKind::Bool);
//! # }
//! ```
//!
//! These are `const` items. Rust places a `const` in the binary only where
//! code uses it, so firmware that never reads `FIELDS` carries none of this
//! data.

/// One variant of an [`Enum`](crate::Enum) type, its name and its value.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct EnumVariant {
    /// The variant's name as written in the source.
    pub name: &'static str,
    /// The variant's discriminant.
    pub value: u8,
}

/// One named flag of a [`Flags`](control_table_derive::Flags) type, its name and its bits.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct FlagDesc {
    /// The flag's name as written in `bitflags!`.
    pub name: &'static str,
    /// The flag's bits. A composite flag has more than one bit set.
    pub mask: u32,
}

/// The type of value a field holds. For an array it is the type of one
/// element.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum FieldKind {
    /// An unsigned integer, little-endian.
    Uint,
    /// A signed integer, little-endian two's complement.
    Int,
    /// An IEEE 754 float, little-endian: an `f32` or an `f64`.
    Float,
    /// A `bool`, one byte that is 0 or 1.
    Bool,
    /// An [`Enum`](crate::Enum) type, one byte that is one of the listed
    /// variants.
    Enum(&'static [EnumVariant]),
    /// A [`Flags`](control_table_derive::Flags) type, a set of bits as wide
    /// as the value. The list has the type's named flags in declaration
    /// order, aliases and composite flags included. A bit the type defines
    /// with `const _ = ...` is accepted from the host but has no entry.
    Flags(&'static [FlagDesc]),
}

/// One field of a table, as a host tool sees it.
///
/// The derives build these. The struct can gain fields in a later release,
/// so other code reads it and does not build it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct FieldDesc {
    /// The field's name as written in the block struct.
    pub name: &'static str,
    /// The field's address in the register map.
    pub addr: u16,
    /// Size of the whole field in bytes. For an array that is all of its
    /// elements together.
    pub width: u16,
    /// Number of elements. It is 1 for a field that is not an array. An
    /// array of arrays counts its innermost elements.
    pub count: u16,
    /// `true` when the host can write the field, `false` for a read-only
    /// field.
    pub writable: bool,
    /// The type of value the field holds, or of one element of an array.
    pub kind: FieldKind,
    /// The smallest value the compare rules allow, inclusive.
    ///
    /// It comes from `ge`, `gt` and `within` with a constant on the right.
    /// A bound that names another field, and any bound on an `abs` field, is
    /// `None`.
    pub min: Option<i32>,
    /// The largest value the compare rules allow, inclusive. Built like
    /// [`min`](Self::min) from `le`, `lt` and `within`.
    pub max: Option<i32>,
}

impl FieldDesc {
    /// Size of one element in bytes. For a field that is not an array it is
    /// the field's [`width`](Self::width).
    pub const fn elem_width(&self) -> u16 {
        match self.count {
            0 => 0,
            n => self.width / n,
        }
    }

    // The derives' constructor: the struct is `non_exhaustive`, so generated
    // code in another crate cannot write it as a literal.
    #[doc(hidden)]
    #[allow(clippy::too_many_arguments)]
    pub const fn __new(
        name: &'static str,
        addr: u16,
        width: u16,
        count: u16,
        writable: bool,
        kind: FieldKind,
        min: Option<i32>,
        max: Option<i32>,
    ) -> Self {
        FieldDesc {
            name,
            addr,
            width,
            count,
            writable,
            kind,
            min,
            max,
        }
    }

    // The filler the derives' const arrays start from.
    #[doc(hidden)]
    pub const EMPTY: FieldDesc = FieldDesc::__new("", 0, 0, 0, false, FieldKind::Uint, None, None);
}
