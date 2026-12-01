use core::fmt;

/// Why a read, write or staged write was refused.
///
/// When more than one problem applies, the first in this order is returned:
/// `OutOfRange`, `Access`, `Validation`.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "defmt", derive(defmt::Format))]
#[non_exhaustive]
pub enum Error {
    /// The span `[addr, addr + len)` goes past the end of the register map.
    OutOfRange,
    /// A write or staged write touches a byte the host may not write. That is
    /// a read-only field, a skipped field, or bytes a section or table leaves
    /// unused.
    Access,
    /// [`StagedWrites`](crate::StagedWrites) has no room for the bytes or for
    /// one more write. Nothing was staged.
    StagingFull,
    /// A rule on a field the write covers refused the new value.
    Validation(ValidationKind),
}

/// Which kind of rule refused a write, inside [`Error::Validation`].
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "defmt", derive(defmt::Format))]
#[non_exhaustive]
pub enum ValidationKind {
    /// A `bool` field got a byte other than 0 or 1, or an
    /// [`Enum`](crate::Enum) field got a byte that is not one of its
    /// variants. An element of a `bool` or enum array is checked the same
    /// way.
    Enum,
    /// A compare rule from `#[ct_field(...)]` failed, like `le`, `within` or
    /// `bits`.
    Compare,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::OutOfRange => f.write_str("the span goes past the end of the register map"),
            Error::Access => f.write_str("the span covers a byte the host cannot write"),
            Error::StagingFull => f.write_str("the staging buffer is full"),
            Error::Validation(kind) => kind.fmt(f),
        }
    }
}

impl fmt::Display for ValidationKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            ValidationKind::Enum => "a byte is not a value of its bool or enum field",
            ValidationKind::Compare => "a value breaks a rule on its field",
        })
    }
}

impl core::error::Error for Error {}

#[cfg(test)]
mod tests {
    use super::*;
    use std::string::ToString;

    #[test]
    fn each_error_says_what_was_refused() {
        assert_eq!(
            Error::OutOfRange.to_string(),
            "the span goes past the end of the register map"
        );
        assert_eq!(
            Error::Access.to_string(),
            "the span covers a byte the host cannot write"
        );
        assert_eq!(Error::StagingFull.to_string(), "the staging buffer is full");
        assert_eq!(
            Error::Validation(ValidationKind::Enum).to_string(),
            "a byte is not a value of its bool or enum field"
        );
        assert_eq!(
            Error::Validation(ValidationKind::Compare).to_string(),
            "a value breaks a rule on its field"
        );
    }

    #[test]
    fn an_error_is_a_std_error() {
        let boxed: std::boxed::Box<dyn core::error::Error> = Error::Access.into();
        assert_eq!(
            boxed.to_string(),
            "the span covers a byte the host cannot write"
        );
    }
}
