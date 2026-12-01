// How a table finds the hooks of its blocks. For generated code only.

/// Runs the write hooks of a block or a section.
///
/// The Block derive implements it for every `H` that implements the hook
/// traits the block names, and for every `H` when the block has no hooks.
/// The Section derive implements it for every `H` its blocks take. So a
/// table's `run_hooks` accepts a hooks value exactly when every hooked block
/// in the table can call it.
#[diagnostic::on_unimplemented(
    message = "`{H}` cannot take the hooks of `{Self}`",
    label = "`{H}` does not implement a hook trait that a block in `{Self}` names",
    note = "implement each trait named by `#[ct_block(hooks = ...)]` or `hook = Trait::method` for `{H}`"
)]
pub trait RunHooks<H: ?Sized> {
    /// Calls the hook of every hooked field that overlaps
    /// `[addr, addr + len)`, with the field's value. `base` is the table
    /// address of `self`.
    fn run_hooks(&self, addr: u16, len: u16, base: u16, hooks: &mut H);

    /// As [`run_hooks`](Self::run_hooks), through a pointer into a shared
    /// cell. It makes no reference to the table and loads each hooked field
    /// one unit at a time.
    ///
    /// # Safety
    ///
    /// `p` points to a `Self` inside a table cell.
    unsafe fn run_hooks_shared(p: *mut Self, addr: u16, len: u16, base: u16, hooks: &mut H);
}
