use core::marker::PhantomData;

/// A field of a table, by address and type: what `get` and `set` on the
/// generated cell take.
///
/// `S` is the section that holds the field and `T` is the type `get` returns
/// and `set` takes. `R` is the type the table holds. It is `T` for every
/// field except one marked `#[ct_field(as = T)]`, where `R` is the field's
/// integer type. The Table derive generates a `field` module next to `addr`,
/// with one token per field, like `field::config::limits::MAX_RATIO`. A token
/// works on the cell of every table that holds section `S`.
pub struct Field<S, T, R = T> {
    addr: u16,
    _ty: Types<S, T, R>,
}

type Types<S, T, R> = PhantomData<fn() -> (S, T, R)>;

impl<S, T, R> Clone for Field<S, T, R> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<S, T, R> Copy for Field<S, T, R> {}

impl<S, T, R> Field<S, T, R> {
    /// Makes a token. Only the derives call it.
    ///
    /// # Safety
    ///
    /// `addr` is the table address of a field of type `R` inside section `S`,
    /// in every table `S` is a [`SectionOf`].
    #[doc(hidden)]
    pub const unsafe fn new(addr: u16) -> Self {
        Field {
            addr,
            _ty: PhantomData,
        }
    }

    /// Returns the field's table address, the same value as its `addr`
    /// constant.
    pub const fn addr(self) -> u16 {
        self.addr
    }
}

impl<S, T, R, const N: usize> Field<S, [T; N], [R; N]> {
    /// Returns the token of element `i`, or `None` when `i >= N`.
    #[inline(always)]
    pub const fn at(self, i: usize) -> Option<Field<S, T, R>> {
        if i >= N {
            return None;
        }
        // `i < N`, so the element lies inside the field: no wrap happens.
        let off = i.wrapping_mul(size_of::<R>()) as u16;
        Some(Field {
            addr: self.addr.wrapping_add(off),
            _ty: PhantomData,
        })
    }

    /// Returns the token of every element, in address order.
    pub fn elems(self) -> impl Iterator<Item = Field<S, T, R>> {
        (0..N).filter_map(move |i| self.at(i))
    }
}

/// A field type that the cell's `get` and `set` move with one load or one
/// store.
///
/// Implemented for `u8`, `i8`, `u16`, `i16`, `u32`, `i32`, `f32`, `bool`, and
/// by the [`Enum`](crate::Enum) and [`Flags`](control_table_derive::Flags)
/// derives. A wider type, like `u64`, is not `Scalar`, so its token does not
/// fit `get` or `set`.
///
/// # Safety
///
/// Only this crate and the derives implement it. The type is 1, 2 or 4 bytes,
/// its alignment equals its size, it has no padding, and every byte pattern
/// a table field of the type can hold is a valid value: for `bool` and an
/// enum, that is what the write checks keep.
pub unsafe trait Scalar: Copy {}

macro_rules! scalar {
    ($($t:ty),*) => {$(
        // SAFETY: a 1, 2 or 4 byte primitive, size equals alignment on every
        // target the derive's alignment assert accepts, every bit pattern
        // valid except `bool`'s, which the write checks keep 0 or 1.
        unsafe impl Scalar for $t {}
    )*};
}
scalar!(u8, i8, u16, i16, u32, i32, f32, bool);

/// Marks `Self` as a section of table `Table`, so its field tokens work on
/// the table's cell.
///
/// # Safety
///
/// Only the Table derive implements it, after checking that the section sits
/// at its `BASE` in `Table`.
pub unsafe trait SectionOf<Table> {}

// The type of a block's `I`th field, so a token in the `field` module names
// it without the block's imports. Implemented by the Block derive. For an
// `as = Type` field it is the `as` type.
#[doc(hidden)]
pub trait FieldType<const I: usize> {
    type T;
}

// The integer an `as = Type` field holds, the token's `R`. Implemented by the
// Block derive for those fields only.
#[doc(hidden)]
pub trait FieldRepr<const I: usize> {
    type R;
}

// `bool` is `u8` 0/1; any other byte is UB on a later typed read.
// Used by the Block derive's generated code.
#[doc(hidden)]
pub const BOOL_ALLOWED: &[u8] = &[0, 1];

/// The valid values of an enum field.
///
/// The [`Enum`](crate::Enum) derive implements this. The Block derive uses `ALLOWED` to
/// refuse any other byte in a field of this type, or in an element of an
/// array of this type, and `VARIANTS` for the field's [`FieldDesc`](crate::FieldDesc).
///
/// # Safety
///
/// Only the [`Enum`](crate::Enum) derive implements it. The write checks trust `ALLOWED`:
/// it lists exactly the discriminants of `Self`, a `#[repr(u8)]` enum. A byte
/// that is not a variant, stored in an enum field, is undefined behavior when
/// firmware reads the field.
#[diagnostic::on_unimplemented(
    message = "`{Self}` does not expose an `ALLOWED` discriminant slice",
    label = "missing `#[derive(control_table::Enum)]`",
    note = "add `#[derive(Enum)]` and `#[repr(u8)]` to `{Self}` to generate `ALLOWED`"
)]
pub unsafe trait HasAllowed {
    /// The discriminant of every variant, in declaration order.
    const ALLOWED: &'static [u8];
    /// The name and discriminant of every variant, in declaration order.
    const VARIANTS: &'static [crate::descriptor::EnumVariant];
}

// What the Block derive reads from a field type that is not a primitive: its
// starting value, the bytes a host may write (an enum), the bits a host may
// set (a flags type) and its descriptor kind. The Block derive goes through
// it for every such type, so a new kind of field type needs no new attribute.
//
// # Safety
//
// Only the `Enum` and `Flags` derives implement it. `ALLOWED` lists exactly
// the valid bytes of a one-byte type. It is `None` only when every bit
// pattern of the type is a valid value.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be a table field",
    label = "this type is not a primitive, an `Enum` type or a `Flags` type",
    note = "Add `#[derive(Enum)]` to a `#[repr(u8)]` enum, or add `#[derive(Flags)]` to the derive list inside its `bitflags!` block (feature `bitflags`)."
)]
pub unsafe trait TypeRules: Scalar {
    const INIT: Self;
    const ALLOWED: Option<&'static [u8]>;
    // The host-write mask, `None` when it covers the whole width.
    const MASK: Option<u32>;
    const KIND: crate::descriptor::FieldKind;
}
