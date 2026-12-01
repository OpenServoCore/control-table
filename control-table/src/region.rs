/// Marks a type that a [`RegionStorage`] can hold.
///
/// The [`Table`](crate::Table) derive implements it for every table struct.
/// It has no methods.
pub trait Region {}

/// Typed access to a table held in a cell, for firmware code.
///
/// The [`Table`](crate::Table) derive implements this for the generated
/// `<Table>Cell`. With the `sync-unsafe-cell` feature, it is also implemented
/// for `core::cell::SyncUnsafeCell<Table>`.
///
/// Firmware code reads and writes fields by name through these methods. They
/// do not run the access checks or the rules of
/// [`RegisterFile`](crate::RegisterFile), since the firmware owns the table.
///
/// ```
/// # use control_table::{Block, RegionStorage, Table};
/// # #[repr(C)]
/// # #[derive(Block)]
/// # pub struct Limits {
/// #     pub max_ratio: u8,
/// #     pub id: u8,
/// # }
/// # mod config {
/// #     use super::Limits;
/// #     use control_table::Section;
/// #     #[repr(C)]
/// #     #[derive(Section)]
/// #     #[ct_section(base = 0, size = 2)]
/// #     pub struct Config {
/// #         pub limits: Limits,
/// #     }
/// # }
/// # #[repr(C)]
/// # #[derive(Table)]
/// # #[ct_table(size = 2)]
/// # pub struct Regs {
/// #     pub config: config::Config,
/// # }
/// static REGS: RegsCell = RegsCell::new();
///
/// # fn main() {
/// REGS.with_mut(|t| t.config.limits.id = 7);
/// let id = REGS.with(|t| t.config.limits.id);
/// assert_eq!(id, 7);
/// # }
/// ```
///
/// # Safety
///
/// Both methods are safe to call, but they hand out references to a table
/// that other code can change through `&self`. The caller keeps the rules in
/// [Concurrency and safety](crate#concurrency-and-safety). In short, only one
/// context writes at a time, no reference is held while another context
/// writes, and neither method is called on the same cell from inside a
/// `with_mut` closure.
pub trait RegionStorage<R: Region> {
    /// Calls `f` with a shared reference to the table and returns its result.
    fn with<T>(&self, f: impl FnOnce(&R) -> T) -> T;
    /// Calls `f` with a mutable reference to the table and returns its
    /// result.
    ///
    /// The writes in `f` are plain Rust stores with no checks. Do not call
    /// `with`, `with_mut` or a [`RegisterFile`](crate::RegisterFile) method on
    /// the same cell from inside `f`.
    fn with_mut<T>(&self, f: impl FnOnce(&mut R) -> T) -> T;
}

/// Raw pointer access to a table held in a cell.
///
/// Use it where a reference does not fit, for example to point a DMA channel
/// at a block, or for a volatile read of one field from an interrupt handler.
/// The [`Table`](crate::Table) derive implements it for `<Table>Cell`.
///
/// # Safety
///
/// An implementation must return a non-null, aligned pointer to a valid `R`
/// that stays valid for as long as `&self`. A wrapper that takes a lock must
/// not implement this trait, because the pointer would outlive the lock.
pub unsafe trait RegionStorageRaw<R: Region>: RegionStorage<R> {
    /// Returns a pointer to the table.
    ///
    /// Reads and writes through it are `unsafe` and follow the rules in
    /// [Concurrency and safety](crate#concurrency-and-safety). A store
    /// through it counts as a write.
    fn region_ptr(&self) -> *mut R;
}

#[cfg(feature = "sync-unsafe-cell")]
impl<R: Region> RegionStorage<R> for core::cell::SyncUnsafeCell<R> {
    fn with<T>(&self, f: impl FnOnce(&R) -> T) -> T {
        // SAFETY: caller upholds RegionStorage's single-writer contract.
        unsafe { f(&*self.get()) }
    }
    fn with_mut<T>(&self, f: impl FnOnce(&mut R) -> T) -> T {
        // SAFETY: caller upholds RegionStorage's single-writer contract.
        unsafe { f(&mut *self.get()) }
    }
}

// SAFETY: `SyncUnsafeCell::get` returns a valid aligned pointer to its inner
// `R`, valid for the cell's lifetime.
#[cfg(feature = "sync-unsafe-cell")]
unsafe impl<R: Region> RegionStorageRaw<R> for core::cell::SyncUnsafeCell<R> {
    fn region_ptr(&self) -> *mut R {
        self.get()
    }
}
