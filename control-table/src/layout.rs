// What the Block and Section derives say about a type, read by the derive
// one level up. Everything here is for generated code only.

use crate::descriptor::FieldDesc;
use crate::rules::{AllowedRule, CmpRule};

/// The layout of a block, with addresses relative to the block.
///
/// # Safety
///
/// Only the Block derive implements it. The Section and Table derives build
/// the register map from these lists, so each one describes the struct's own
/// fields: `WRITABLE` the `(offset, size)` of every field the host may write,
/// `UNITS` the `(offset, size, unit width)` of every field, and the rules the
/// fields at their offsets, with an allowed rule for every `bool` and enum
/// byte the host may write.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a block",
    label = "a section field is a `#[derive(Block)]` struct, or is marked `#[ct_section(skip)]`"
)]
pub unsafe trait BlockLayout {
    const WRITABLE: &'static [(u16, u16)];
    const CMP_RULES: &'static [CmpRule];
    const ALLOWED_RULES: &'static [AllowedRule];
    const FIELDS: &'static [FieldDesc];
    const UNITS: &'static [(u16, u16, u16)];
}

/// The layout of a section, with table addresses.
///
/// # Safety
///
/// Only the Section derive implements it, from the [`BlockLayout`] of the
/// section's blocks moved to their place in the section. `BASE` and `SIZE`
/// are the values of `#[ct_section(...)]`.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a section",
    label = "a table field is a `#[derive(Section)]` struct, or is marked `#[ct_table(skip)]`"
)]
pub unsafe trait SectionLayout {
    const BASE: u16;
    const SIZE: u16;
    const WRITABLE: &'static [(u16, u16)];
    const CMP_RULES: &'static [CmpRule];
    const ALLOWED_RULES: &'static [AllowedRule];
    const FIELDS: &'static [FieldDesc];
    const UNITS: &'static [(u16, u16, u16)];
}
