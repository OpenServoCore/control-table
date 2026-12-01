/// Why a read, write or staged write was refused.
///
/// When more than one problem applies, the first in this order is returned:
/// `OutOfRange`, `AccessError`, `ValidationError`.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "defmt", derive(defmt::Format))]
#[non_exhaustive]
pub enum Error {
    /// The span `[addr, addr + len)` goes past the end of the register map.
    OutOfRange,
    /// A write or staged write touches a byte the host may not write. That is
    /// a read-only field, a skipped field, or bytes a section or table leaves
    /// unused.
    AccessError,
    /// [`StagedWrites`](crate::StagedWrites) has no room for the bytes or for one more entry.
    /// Nothing was staged.
    StagingFull,
    /// A rule on a field the write covers refused the new value.
    ValidationError(ValidationKind),
}

/// Which kind of rule refused a write, inside [`Error::ValidationError`].
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "defmt", derive(defmt::Format))]
pub enum ValidationKind {
    /// A `bool` field got a byte other than 0 or 1, or an [`Enum`](crate::Enum) field got
    /// a byte that is not one of its variants. An element of a `bool` or
    /// enum array is checked the same way.
    Enum,
    /// A compare rule from `#[ct_field(...)]` failed, like `le`, `within` or
    /// `bits`.
    Compare,
}
