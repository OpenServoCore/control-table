use core::marker::PhantomData;

/// A field of a table, by address and type: what `get` and `set` on the
/// generated cell take.
///
/// `S` is the section that holds the field and `T` is the field's type. The
/// Table derive generates a `field` module next to `addr`, with one token per
/// field, like `field::config::limits::MAX_RATIO`. A token works on the cell
/// of every table that holds section `S`.
pub struct Field<S, T> {
    addr: u16,
    _ty: PhantomData<fn() -> (S, T)>,
}

impl<S, T> Clone for Field<S, T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<S, T> Copy for Field<S, T> {}

impl<S, T> Field<S, T> {
    /// Makes a token. Only the derives call it.
    ///
    /// # Safety
    ///
    /// `addr` is the table address of a field of type `T` inside section `S`,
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

impl<S, T, const N: usize> Field<S, [T; N]> {
    /// Returns the token of element `i`, or `None` when `i >= N`.
    #[inline(always)]
    pub const fn at(self, i: usize) -> Option<Field<S, T>> {
        if i >= N {
            return None;
        }
        // `i < N`, so the element lies inside the field: no wrap happens.
        let off = i.wrapping_mul(size_of::<T>()) as u16;
        Some(Field {
            addr: self.addr.wrapping_add(off),
            _ty: PhantomData,
        })
    }

    /// Returns the token of every element, in address order.
    pub fn elems(self) -> impl Iterator<Item = Field<S, T>> {
        (0..N).filter_map(move |i| self.at(i))
    }
}

/// A field type that the cell's `get` and `set` move with one load or one
/// store.
///
/// Implemented for `u8`, `i8`, `u16`, `i16`, `u32`, `i32`, `f32`, `bool`, and
/// by the [`Enum`](crate::Enum) derive. A wider type, like `u64`, is not
/// `Scalar`, so its token does not fit `get` or `set`.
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
// it without the block's imports. Implemented by the Block derive.
#[doc(hidden)]
pub trait FieldType<const I: usize> {
    type T;
}
