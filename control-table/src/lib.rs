#![doc = include_str!("../docs/overview.md")]
#![doc = include_str!("../docs/layout.md")]
#![doc = include_str!("../docs/flags.md")]
#![doc = include_str!("../docs/holding.md")]
#![doc = include_str!("../docs/fields.md")]
#![doc = include_str!("../docs/bytes.md")]
#![doc = include_str!("../docs/staging.md")]
#![doc = include_str!("../docs/hooks.md")]
#![doc = include_str!("../docs/host.md")]
#![doc = include_str!("../docs/design.md")]
#![doc = include_str!("../docs/features.md")]
#![no_std]
#![cfg_attr(feature = "fn-align", feature(fn_align))]

#[cfg(any(test, feature = "host"))]
extern crate std;

pub mod descriptor;
mod error;
mod field;
#[cfg(feature = "host")]
pub mod host;
// The hidden modules hold what `__private` re-exports, so their items stay
// out of the docs.
#[doc(hidden)]
mod hooks;
#[doc(hidden)]
mod layout;
mod map;
#[doc(hidden)]
mod rules;
mod stage;
#[doc(hidden)]
mod units;
#[doc(hidden)]
mod view;

#[cfg(feature = "bitflags")]
#[doc(hidden)]
mod flags;

pub use error::{Error, ValidationKind};
pub use field::{Field, Scalar, SectionOf};
pub use stage::{Snapshot, StagedWrites};

#[cfg(feature = "bitflags")]
pub use control_table_derive::Flags;
pub use control_table_derive::{Block, Enum, Section, Table};

pub use descriptor::{EnumVariant, FieldDesc, FieldKind, FlagDesc};
pub use map::{RegisterFile, RegisterMap};

// What the derives' generated code calls. None of it is public API: it can
// change in any release, and only code the derives write may use it.
#[doc(hidden)]
pub mod __private {
    pub use crate::field::{BOOL_ALLOWED, FieldRepr, FieldType, TypeRules};
    #[cfg(feature = "bitflags")]
    pub use crate::flags::*;
    pub use crate::hooks::RunHooks;
    pub use crate::layout::{BlockLayout, SectionLayout};
    pub use crate::rules::*;
    pub use crate::units::{load_field, store_field, unit_width};
    pub use crate::view::View;
}

// The README has a `Flags` example, so its code needs the feature.
#[cfg(all(doctest, feature = "bitflags"))]
#[doc = include_str!("../../README.md")]
struct ReadmeDoctests;
