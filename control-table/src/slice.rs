// Short-slice helpers. With the `tinyslice` feature on they are the ones from
// the `tinyslice` crate. With it off they are the standard methods. Both
// behave the same.

#[cfg(feature = "tinyslice")]
pub(crate) use tinyslice::{contains, copy_at_most, copy_from_split, copy_nonoverlapping};

#[cfg(not(feature = "tinyslice"))]
pub(crate) use standard::{contains, copy_at_most, copy_from_split, copy_nonoverlapping};

#[cfg(not(feature = "tinyslice"))]
mod standard {
    pub(crate) use core::ptr::copy_nonoverlapping;

    struct Cap<const MAX: usize>;

    impl<const MAX: usize> Cap<MAX> {
        const OK: () = assert!(MAX <= 4, "the cap is at most 4 elements");
    }

    #[inline(always)]
    pub(crate) fn copy_at_most<T: Copy, const MAX: usize>(dst: &mut [T], src: &[T]) -> usize {
        let () = Cap::<MAX>::OK;
        let n = dst.len().min(src.len()).min(MAX);
        dst[..n].copy_from_slice(&src[..n]);
        n
    }

    #[inline(always)]
    pub(crate) fn copy_from_split<T: Copy>(dst: &mut [T], head: &[T], tail: &[T]) {
        let (a, b) = dst.split_at_mut(head.len());
        a.copy_from_slice(head);
        b.copy_from_slice(tail);
    }

    #[inline(always)]
    pub(crate) fn contains(haystack: &[u8], byte: u8) -> bool {
        haystack.contains(&byte)
    }
}
