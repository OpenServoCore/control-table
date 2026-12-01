// Short-slice helpers. With the `tinyslice` feature on they are the ones from
// the `tinyslice` crate. With it off they are the standard methods. Both
// behave the same.

#[cfg(feature = "tinyslice")]
pub(crate) use tinyslice::{
    contains, copy_at_most, copy_from_split_at_most, copy_nonoverlapping, put_le_bytes,
    read_le_bytes, write_le_bytes,
};

#[cfg(not(feature = "tinyslice"))]
pub(crate) use standard::{
    contains, copy_at_most, copy_from_split_at_most, copy_nonoverlapping, put_le_bytes,
    read_le_bytes, write_le_bytes,
};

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
    pub(crate) fn copy_from_split_at_most<T: Copy, const MAX: usize>(
        dst: &mut [T],
        head: &[T],
        tail: &[T],
    ) -> usize {
        let () = Cap::<MAX>::OK;
        let n = dst
            .len()
            .min(MAX)
            .min(head.len().saturating_add(tail.len()));
        let h = n.min(head.len());
        dst[..h].copy_from_slice(&head[..h]);
        dst[h..n].copy_from_slice(&tail[..n - h]);
        n
    }

    #[inline(always)]
    pub(crate) unsafe fn write_le_bytes(dst: *mut u8, v: u32, n: usize) {
        // SAFETY: forwarded, for `min(n, 4)` bytes.
        unsafe { core::ptr::copy_nonoverlapping(v.to_le_bytes().as_ptr(), dst, n.min(4)) }
    }

    #[inline(always)]
    pub(crate) unsafe fn read_le_bytes(src: *const u8, n: usize) -> u32 {
        let mut b = [0u8; 4];
        // SAFETY: forwarded, for `min(n, 4)` bytes.
        unsafe { core::ptr::copy_nonoverlapping(src, b.as_mut_ptr(), n.min(4)) };
        u32::from_le_bytes(b)
    }

    #[inline(always)]
    pub(crate) fn put_le_bytes(dst: &mut [u8], v: u32) -> usize {
        let n = dst.len().min(4);
        dst[..n].copy_from_slice(&v.to_le_bytes()[..n]);
        n
    }

    #[inline(always)]
    pub(crate) fn contains(haystack: &[u8], byte: u8) -> bool {
        haystack.contains(&byte)
    }
}
