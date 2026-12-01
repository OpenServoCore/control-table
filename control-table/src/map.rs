use crate::Error;
use crate::rules::{self, for_each_rule};
use crate::stage::StagedWrites;
use crate::units::{read_fields, store_fields, store_units};
use crate::view::View;

// Hand-implemented in this crate's tests; the Table derive implements it for
// the generated cell.
/// The layout of a register map. That is its size, which bytes the host may
/// write and its rules.
///
/// The [`Table`](crate::Table) derive implements this for the generated
/// `<Table>Cell`, and every `RegisterMap` gets the byte methods of
/// [`RegisterFile`]. Use it to read the layout, for example
/// `<RegsCell as RegisterMap>::SIZE`.
///
/// # Safety
///
/// Only the Table derive implements it. [`RegisterFile`] trusts every item:
/// [`base`](Self::base) returns a non-null pointer to `SIZE` bytes that stay
/// valid for as long as `&self` and that can be written through `&self`, the
/// constants describe those bytes, every `bool` and enum byte the host may
/// write has its rule, and the hidden unit map names the width every typed
/// access of each byte uses, each unit aligned for its width at `base`.
/// Every rule names whole units: each byte an allowed rule checks, and each
/// field a compare rule reads, is one unit of the rule's width.
pub unsafe trait RegisterMap {
    /// Size of the register map in bytes.
    const SIZE: usize;
    /// Which bytes the host may write, one bit per byte. Bit `i % 32` of word
    /// `i / 32` is set when byte `i` is writable. The length is
    /// `SIZE.div_ceil(32)`.
    const WRITABLE: &'static [u32];
    /// The descriptor of every field that is not skipped, in address order,
    /// with table addresses. A table struct `Regs` has the same list as
    /// `Regs::FIELDS`.
    const FIELDS: &'static [crate::descriptor::FieldDesc] = &[];
    // Every compare rule, address-ordered (table-absolute addresses).
    #[doc(hidden)]
    const CMP_RULES: &'static [rules::CmpRule] = &[];
    // Every enum/bool rule, address-ordered.
    #[doc(hidden)]
    const ALLOWED_RULES: &'static [rules::AllowedRule] = &[];
    // Per `RULE_CHUNK` bytes, the first `CMP_RULES` index a write starting
    // there can overlap (`cmp_from`). Empty scans from the first rule.
    #[doc(hidden)]
    const CMP_FROM: &'static [u8] = &[];
    // As `CMP_FROM`, into `ALLOWED_RULES` (`allowed_from`).
    #[doc(hidden)]
    const ALLOWED_FROM: &'static [u8] = &[];
    // One bit per byte, laid out like `WRITABLE`, set where a unit starts: a
    // field of up to 4 bytes is one unit, an array one unit per element, a
    // wider field one per 4 bytes. Units are 1, 2 or 4 bytes, naturally
    // aligned, and never cross a 4-aligned address; the bits of the bytes
    // past `SIZE` up to the next multiple of 4 are set. A missing word reads
    // as all set (one unit per byte).
    #[doc(hidden)]
    const UNIT_START: &'static [u32] = &[];
    /// Pointer to byte 0 of the register map.
    ///
    /// Reading or writing through it is `unsafe`: make a reference only while
    /// no other context can touch the table, and access a field another
    /// context stores with one load or store of the field's width.
    fn base(&self) -> *mut u8;
}

/// Validate `[addr, addr+o1.len()+o2.len())` against the flat map: bounds ->
/// writable mask -> rules, in that precedence. The view is live storage
/// plus this op's `o1`/`o2` overlay only (previously staged entries are not
/// visible). `o2` continues after `o1` at the ring seam; it is empty for a
/// contiguous write.
fn validate<M: RegisterMap + ?Sized>(m: &M, addr: u16, o1: &[u8], o2: &[u8]) -> Result<(), Error> {
    let total = o1.len() + o2.len();
    if total == 0 {
        return Ok(());
    }
    let lo = addr as usize;
    let hi = match lo.checked_add(total) {
        Some(h) => h,
        None => return Err(Error::OutOfRange),
    };
    if hi > M::SIZE {
        return Err(Error::OutOfRange);
    }
    // Writable-mask check a word at a time: interior words must equal `!0`; the
    // (up to two) edge words test only their covered bit-spans. `src` is non-
    // empty here, so `hi - 1` never underflows.
    let first = lo / 32;
    let last = (hi - 1) / 32;
    for wi in first..=last {
        let word_lo = wi * 32;
        let start_bit = lo.saturating_sub(word_lo);
        let end_bit = (hi - word_lo).min(32);
        // u32 shifts only - a runtime u64 shift is an __ashldi3 libcall on
        // RV32E. `start_bit < 32` always; branch on the one amount that would
        // overflow a u32 shift.
        let covered = if end_bit == 32 {
            !0u32
        } else {
            (1u32 << end_bit) - 1
        };
        let mask = covered & !((1u32 << start_bit) - 1);
        let w = M::WRITABLE.get(wi).copied().unwrap_or(0);
        if (w & mask) != mask {
            return Err(Error::Access);
        }
    }

    // SAFETY: `RegisterMap` promises `SIZE` bytes at `base` for `&m`, valid
    // for reads and writes.
    let view = unsafe { View::new_split(m.base() as *const u8, M::SIZE, addr, o1, o2) };
    // SAFETY (both rules): `RegisterMap` promises every rule names whole
    // units, and every typed access and every store of the safe byte path
    // uses those units.
    for_each_rule::<M>(
        lo,
        hi,
        |r| unsafe { rules::check_allowed(&view, r.addr, r.allowed) },
        |r| unsafe { rules::check_cmp(&view, r.addr, r.spec, r.val) },
    )
}

/// Read and write a register map by address and length, the way a host does.
///
/// Every [`RegisterMap`] implements this, so the generated `<Table>Cell` has
/// these methods. Bring the trait into scope with
/// `use control_table::RegisterFile;`.
///
/// No method takes a lock. `read`, `write`, `write_split` and
/// `commit_staged` load and store each field of up to 4 bytes whole, with
/// one atomic access of the field's own width, so a reader that interrupts
/// a write sees each such field all old or all new. The writing methods
/// check the bytes before they store anything. See
/// [Reading and writing bytes](crate#reading-and-writing-bytes) for the
/// checks and their order.
pub trait RegisterFile: RegisterMap {
    /// Copies the `dst.len()` bytes of the register map at `addr` into
    /// `dst`.
    ///
    /// Any byte can be read, read-only and skipped ones included. An empty
    /// `dst` reads nothing.
    ///
    /// # Errors
    ///
    /// [`Error::OutOfRange`] when `addr + dst.len()` is past the end of the
    /// map. `dst` is left untouched then.
    fn read(&self, addr: u16, dst: &mut [u8]) -> Result<(), Error> {
        match (addr as usize).checked_add(dst.len()) {
            Some(hi) if hi <= Self::SIZE => {}
            _ => return Err(Error::OutOfRange),
        }
        // SAFETY: the span is inside the map.
        unsafe { read_fields(self.base(), Self::UNIT_START, addr as usize, dst) };
        Ok(())
    }

    /// Returns a raw pointer to the `len` bytes at `addr`, for DMA or a copy
    /// that the caller arranges.
    ///
    /// Reading through it is `unsafe`. The caller reads a field that another
    /// context can store with one load of the field's width or with DMA, and
    /// never turns the span into a slice while a store can happen.
    ///
    /// # Errors
    ///
    /// [`Error::OutOfRange`] when `addr + len` is past the end of the map.
    fn span(&self, addr: u16, len: u16) -> Result<*const [u8], Error> {
        if addr as usize + len as usize > Self::SIZE {
            return Err(Error::OutOfRange);
        }
        let p = self.base().wrapping_add(addr as usize);
        Ok(core::ptr::slice_from_raw_parts(p, len as usize))
    }

    /// Checks `src`, then stores it at `addr`.
    ///
    /// On an error nothing is stored. An empty `src` stores nothing and
    /// returns `Ok`, whatever the address. A span that covers part of a 2 or
    /// 4 byte field loads the field, lays the new bytes over it and stores
    /// it whole.
    ///
    /// # Errors
    ///
    /// - [`Error::OutOfRange`] when the span goes past the end of the map.
    /// - [`Error::Access`] when the span touches a byte that is not
    ///   writable.
    /// - [`Error::Validation`] when a rule on a field the span covers
    ///   refuses the new value.
    fn write(&self, addr: u16, src: &[u8]) -> Result<(), Error> {
        self.write_split(addr, src, &[])
    }

    /// Like [`write`](RegisterFile::write), with the source in two pieces.
    ///
    /// `head` goes at `addr` and `tail` right after it. Use it when the bytes
    /// come out of a ring buffer and wrap around its end. Pass an empty
    /// `tail` otherwise.
    fn write_split(&self, addr: u16, head: &[u8], tail: &[u8]) -> Result<(), Error> {
        self.check_split(addr, head, tail)?;
        // SAFETY: `check_split` put the span inside the map.
        unsafe { store_fields(self.base(), Self::UNIT_START, addr as usize, head, tail) };
        Ok(())
    }

    /// Runs the checks of [`write_split`](RegisterFile::write_split) without
    /// storing anything.
    ///
    /// The rules see `head` and `tail` in place of the live bytes they would
    /// replace. It pairs with [`store_split`](RegisterFile::store_split) when
    /// the caller needs to act between the check and the store.
    ///
    /// # Errors
    ///
    /// The same as [`write`](RegisterFile::write).
    fn check_split(&self, addr: u16, head: &[u8], tail: &[u8]) -> Result<(), Error> {
        validate(self, addr, head, tail)
    }

    /// Stores `head` then `tail` at `addr` without any check, one store per
    /// naturally aligned unit of 1, 2 or 4 bytes.
    ///
    /// This is the store half of [`write_split`](RegisterFile::write_split),
    /// with the units picked from the address instead of the fields. A span
    /// that goes past the end of the map is dropped and nothing is stored.
    ///
    /// # Safety
    ///
    /// - The caller must pass only bytes that passed
    ///   [`check_split`](RegisterFile::check_split) at this address on this
    ///   table type and have not changed since. Other bytes can put a value
    ///   in a `bool` or enum field that is not one of its values.
    /// - The caller must call it only where no typed access of another width
    ///   can overlap one of its stores. This holds on a single core. A 4-byte
    ///   unit can cover two 2-byte fields, and a 1-byte unit part of a wider
    ///   field.
    unsafe fn store_split(&self, addr: u16, head: &[u8], tail: &[u8]) {
        if addr as usize + head.len() + tail.len() > Self::SIZE {
            return;
        }
        // SAFETY: span bounds-checked above; the caller keeps the contract
        // above.
        unsafe { store_units(self.base().add(addr as usize), head, tail) }
    }

    /// Checks that `bytes` hold a valid value in every `bool` and enum field
    /// they cover, taken as the bytes of the register map at `addr`.
    ///
    /// This is the check for bytes that did not come from the host, like an
    /// image the firmware saved to flash and reads back at boot. It runs only
    /// the `bool` and enum rules, the ones that keep the table's memory
    /// valid. It does not look at what is writable, and it runs no compare
    /// rule. It needs no table, so it is called on the cell type:
    /// `RegsCell::check_values(addr, bytes)`.
    ///
    /// # Errors
    ///
    /// - [`Error::OutOfRange`] when the span goes past the end of the map.
    /// - [`Error::Validation`] with [`ValidationKind::Enum`] when a byte is
    ///   not a value of its `bool` or enum field.
    ///
    /// [`ValidationKind::Enum`]: crate::ValidationKind::Enum
    fn check_values(addr: u16, bytes: &[u8]) -> Result<(), Error> {
        let lo = addr as usize;
        let hi = match lo.checked_add(bytes.len()) {
            Some(hi) if hi <= Self::SIZE => hi,
            _ => return Err(Error::OutOfRange),
        };
        for r in rules::allowed_rules_in::<Self>(lo, hi) {
            match bytes.get(r.addr as usize - lo) {
                Some(b) if !r.allowed.contains(b) => {
                    return Err(Error::Validation(crate::ValidationKind::Enum));
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Stores `src` at `addr` as the firmware does, without the host's
    /// checks. It is the byte form of the cell's `set`.
    ///
    /// The host's [`write`](RegisterFile::write) refuses a read-only byte and
    /// runs the compare rules. This does neither, so the firmware can fill
    /// read-only fields and restore saved values with it. It still runs
    /// [`check_values`](RegisterFile::check_values) first, so it cannot put a
    /// byte that is not one of its values into a `bool` or enum field. Each
    /// field is stored whole, like `write` stores. An empty `src` stores
    /// nothing.
    ///
    /// # Errors
    ///
    /// The errors of [`check_values`](RegisterFile::check_values). On an
    /// error nothing is stored.
    fn set_bytes(&self, addr: u16, src: &[u8]) -> Result<(), Error> {
        Self::check_values(addr, src)?;
        // SAFETY: `check_values` put the span inside the map and kept every
        // `bool` and enum byte valid.
        unsafe { store_fields(self.base(), Self::UNIT_START, addr as usize, src, &[]) };
        Ok(())
    }

    /// Checks `src` like [`write`](RegisterFile::write), then adds it to
    /// `staged` instead of storing it.
    ///
    /// The check sees the live table with `src` on top. It does not see
    /// writes already in `staged`. Call
    /// [`commit_staged`](RegisterFile::commit_staged) to store them. See
    /// [Staged writes](crate#staged-writes).
    ///
    /// # Errors
    ///
    /// The errors of [`write`](RegisterFile::write), and
    /// [`Error::StagingFull`] when `staged` has no room. On an error nothing
    /// is staged.
    fn stage<const BYTES: usize, const WRITES: usize>(
        &self,
        addr: u16,
        src: &[u8],
        staged: &mut StagedWrites<Self, BYTES, WRITES>,
    ) -> Result<(), Error> {
        self.stage_split(addr, src, &[], staged)
    }

    /// Like [`stage`](RegisterFile::stage), with the source in two pieces.
    ///
    /// `head` and `tail` become one staged write at `addr`.
    fn stage_split<const BYTES: usize, const WRITES: usize>(
        &self,
        addr: u16,
        head: &[u8],
        tail: &[u8],
        staged: &mut StagedWrites<Self, BYTES, WRITES>,
    ) -> Result<(), Error> {
        validate(self, addr, head, tail)?;
        staged.push_split(addr, head, tail)
    }

    /// Stages `head` then `tail` at `addr` without checking them.
    ///
    /// For firmware that has already run
    /// [`check_split`](RegisterFile::check_split) on a frame and decides
    /// afterwards whether to store or to stage it.
    ///
    /// # Errors
    ///
    /// [`Error::StagingFull`] when `staged` has no room. Nothing is staged
    /// then.
    ///
    /// # Safety
    ///
    /// The caller must make sure that `head` and `tail` passed
    /// [`check_split`](RegisterFile::check_split) at `addr` on this table type
    /// and have not changed since.
    unsafe fn stage_split_unchecked<const BYTES: usize, const WRITES: usize>(
        &self,
        addr: u16,
        head: &[u8],
        tail: &[u8],
        staged: &mut StagedWrites<Self, BYTES, WRITES>,
    ) -> Result<(), Error> {
        staged.push_split(addr, head, tail)
    }

    /// Stores every staged write, oldest first, then empties `staged`.
    ///
    /// Where two staged writes cover the same byte, the later one wins. The
    /// bytes are not checked again. Each write is stored like
    /// [`write`](RegisterFile::write) stores, one unit per field.
    fn commit_staged<const BYTES: usize, const WRITES: usize>(
        &self,
        staged: &mut StagedWrites<Self, BYTES, WRITES>,
    ) {
        for (addr, data) in staged.iter() {
            if addr as usize + data.len() <= Self::SIZE {
                // SAFETY: the span is inside the map.
                unsafe { store_fields(self.base(), Self::UNIT_START, addr as usize, data, &[]) };
            }
        }
        staged.clear();
    }
}

impl<M: RegisterMap> RegisterFile for M {}

#[cfg(test)]
mod tests;
