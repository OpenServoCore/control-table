use crate::Error;
use core::fmt;
use core::marker::PhantomData;
use core::mem::MaybeUninit;

#[derive(Copy, Clone)]
struct Entry {
    addr: u16,
    len: u16,
    data_off: u16,
}

impl Entry {
    const fn end(&self) -> usize {
        self.data_off as usize + self.len as usize
    }
}

/// A point in a [`StagedWrites`] buffer, from [`StagedWrites::snapshot`].
///
/// Pass it to [`revert_to`](StagedWrites::revert_to) to drop the writes staged
/// after it, or to [`iter_from`](StagedWrites::iter_from) to walk them.
/// Several can be held at once, for example one per nested message.
///
/// A snapshot is the number of writes the buffer held when it was taken. It
/// is meant for the buffer it came from. Used after that buffer was reverted
/// or cleared to an earlier point, or on another buffer, it still names a
/// count of writes: `revert_to` keeps that many and `iter_from` skips that
/// many.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    writes: u16,
}

/// A fixed-size buffer of writes that passed their checks and wait for a
/// commit.
///
/// Fill it with [`RegisterFile::stage`](crate::RegisterFile::stage) and store
/// it with [`RegisterFile::commit_staged`](crate::RegisterFile::commit_staged).
/// It is plain data with no reference to a table, so it can be kept in a
/// `static` or on the stack. See [Staged writes](crate#staged-writes).
///
/// `M` is the type of the table it was staged on, the generated
/// `<Table>Cell`. Only that table type can stage into it and commit it, and
/// only its `stage` methods add to it, after their checks.
///
/// `BYTES` is the room for staged data, summed over the writes, and `WRITES`
/// is the number of writes it holds. `BYTES` must hold the largest single
/// write. Both are at most 65535, or the build fails. The defaults are 256
/// bytes and 16 writes, so `StagedWrites<RegsCell>` names a buffer of that
/// size.
///
/// ```
/// # use control_table::{Block, RegisterFile, StagedWrites, Table};
/// # #[repr(C)]
/// # #[derive(Block)]
/// # pub struct Limits {
/// #     pub id: u8,
/// # }
/// # mod config {
/// #     use super::Limits;
/// #     use control_table::Section;
/// #     #[repr(C)]
/// #     #[derive(Section)]
/// #     #[ct_section(base = 0, size = 1)]
/// #     pub struct Config {
/// #         pub limits: Limits,
/// #     }
/// # }
/// # #[repr(C)]
/// # #[derive(Table)]
/// # #[ct_table(size = 1)]
/// # pub struct Regs {
/// #     pub config: config::Config,
/// # }
/// # fn main() {
/// // Room for 64 bytes in at most 8 writes.
/// let mut staged = StagedWrites::<RegsCell, 64, 8>::new();
///
/// let regs = RegsCell::new();
/// regs.stage(addr::config::limits::ID, &[7], &mut staged).unwrap();
/// assert_eq!(staged.len(), 1);
/// regs.commit_staged(&mut staged);
/// assert_eq!(regs.get(field::config::limits::ID), 7);
/// # }
/// ```
pub struct StagedWrites<M: ?Sized, const BYTES: usize = 256, const WRITES: usize = 16> {
    // `data[..data_len]` and `entries[..entry_len]` are initialized. Every
    // entry's bytes lie inside `data[..data_len]`, in entry order, and
    // `data_len` is the end of the last entry's bytes (0 with no entry).
    data: [MaybeUninit<u8>; BYTES],
    entries: [MaybeUninit<Entry>; WRITES],
    data_len: usize,
    entry_len: usize,
    _table: PhantomData<fn(&M)>,
}

impl<M: ?Sized, const BYTES: usize, const WRITES: usize> StagedWrites<M, BYTES, WRITES> {
    /// Returns an empty buffer.
    pub const fn new() -> Self {
        const {
            assert!(
                BYTES <= u16::MAX as usize && WRITES <= u16::MAX as usize,
                "a StagedWrites buffer holds at most 65535 bytes and 65535 writes",
            );
        }
        Self {
            data: [MaybeUninit::uninit(); BYTES],
            entries: [MaybeUninit::uninit(); WRITES],
            data_len: 0,
            entry_len: 0,
            _table: PhantomData,
        }
    }

    /// Drops every staged write.
    pub fn clear(&mut self) {
        self.data_len = 0;
        self.entry_len = 0;
    }

    /// Returns `true` when nothing is staged.
    pub const fn is_empty(&self) -> bool {
        self.entry_len == 0
    }

    /// Returns the number of staged writes.
    pub const fn len(&self) -> usize {
        self.entry_len
    }

    /// Marks the current end of the buffer, for a later
    /// [`revert_to`](Self::revert_to) or [`iter_from`](Self::iter_from).
    pub const fn snapshot(&self) -> Snapshot {
        Snapshot {
            writes: self.entry_len as u16,
        }
    }

    /// Drops every write staged after `snap` was taken.
    ///
    /// The writes staged before it stay. A snapshot that counts more writes
    /// than the buffer holds changes nothing.
    pub fn revert_to(&mut self, snap: &Snapshot) {
        let keep = snap.writes as usize;
        if keep >= self.entry_len {
            return;
        }
        // The data ends where the last kept write ends, whatever the buffer
        // held when `snap` was taken.
        self.data_len = match keep.checked_sub(1).and_then(|i| self.entries().get(i)) {
            Some(last) => last.end(),
            None => 0,
        };
        self.entry_len = keep;
    }

    fn entries(&self) -> &[Entry] {
        // SAFETY: `entries[..entry_len]` is initialized.
        unsafe { core::slice::from_raw_parts(self.entries.as_ptr().cast(), self.entry_len) }
    }

    fn data(&self) -> &[u8] {
        // SAFETY: `data[..data_len]` is initialized.
        unsafe { core::slice::from_raw_parts(self.data.as_ptr().cast(), self.data_len) }
    }

    // One staged write at `addr`, without any check: `stage_split` checks
    // first. `StagingFull` when the bytes or one more write do not fit, and
    // nothing is staged then.
    pub(crate) fn push_split(&mut self, addr: u16, head: &[u8], tail: &[u8]) -> Result<(), Error> {
        let data_off = self.data_len;
        let total = head.len() + tail.len();
        if data_off + total > BYTES || self.entry_len >= WRITES {
            return Err(Error::StagingFull);
        }
        // SAFETY: the check above leaves room for `total` bytes past
        // `data_off` and for one entry. The copies write exactly those bytes
        // before the lengths cover them.
        unsafe {
            let dst = self.data.as_mut_ptr().cast::<u8>().add(data_off);
            copy_bytes(dst, head);
            copy_bytes(dst.add(head.len()), tail);
            self.entries
                .as_mut_ptr()
                .cast::<Entry>()
                .add(self.entry_len)
                .write(Entry {
                    addr,
                    len: total as u16,
                    data_off: data_off as u16,
                });
        }
        self.data_len = data_off + total;
        self.entry_len += 1;
        Ok(())
    }

    /// Returns every staged write as `(addr, bytes)`, oldest first.
    pub fn iter(&self) -> impl Iterator<Item = (u16, &[u8])> + '_ {
        self.iter_from(&Snapshot { writes: 0 })
    }

    /// Returns the writes staged after `snap` as `(addr, bytes)`, oldest
    /// first.
    ///
    /// A snapshot that counts more writes than the buffer holds gives an
    /// empty walk.
    pub fn iter_from(&self, snap: &Snapshot) -> impl Iterator<Item = (u16, &[u8])> + '_ {
        // `get` keeps the walk free of a panic path. Every entry's range is
        // inside `data` by construction.
        let data = self.data();
        self.entries()
            .get(snap.writes as usize..)
            .unwrap_or(&[])
            .iter()
            .map(move |e| {
                (
                    e.addr,
                    data.get(e.data_off as usize..e.end()).unwrap_or(&[]),
                )
            })
    }
}

/// Volatile keeps it a loop: a plain copy loop compiles to a `memcpy` call.
///
/// # Safety
/// `dst` must be valid for `src.len()` byte writes.
#[inline(always)]
unsafe fn copy_bytes(dst: *mut u8, src: &[u8]) {
    for (i, &b) in src.iter().enumerate() {
        // SAFETY: forwarded.
        unsafe { dst.add(i).write_volatile(b) };
    }
}

impl<M: ?Sized, const BYTES: usize, const WRITES: usize> Default
    for StagedWrites<M, BYTES, WRITES>
{
    fn default() -> Self {
        Self::new()
    }
}

impl<M: ?Sized, const BYTES: usize, const WRITES: usize> fmt::Debug
    for StagedWrites<M, BYTES, WRITES>
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type Staged = StagedWrites<(), 32, 4>;

    #[test]
    fn push_split_lands_contiguously_and_rejects_whole() {
        let mut s = Staged::new();
        s.push_split(7, &[1, 2, 3], &[4, 5]).unwrap();
        s.push_split(9, &[6], &[]).unwrap();
        assert!(s.iter().eq([(7, &[1, 2, 3, 4, 5][..]), (9, &[6][..])]));

        let fill = [0u8; 32];
        let room = 32 - 6;
        assert_eq!(
            s.push_split(1, &fill[..room], &[0]),
            Err(Error::StagingFull)
        );
        assert_eq!(s.data_len, 6, "a rejected push stages no byte");
        s.push_split(1, &fill[..room - 1], &[0]).unwrap();
        assert_eq!(s.data_len, 32);
    }

    #[test]
    fn the_write_count_rejects_with_nothing_staged() {
        let mut s = Staged::new();
        for a in 0..4 {
            s.push_split(a, &[1], &[]).unwrap();
        }
        assert_eq!(s.push_split(0, &[2], &[3]), Err(Error::StagingFull));
        assert_eq!((s.len(), s.data_len), (4, 4));
    }

    #[test]
    fn revert_drops_the_writes_after_the_snapshot() {
        let mut s = Staged::new();
        s.push_split(1, &[1, 2], &[]).unwrap();
        let snap = s.snapshot();
        s.push_split(2, &[3], &[]).unwrap();
        s.push_split(3, &[4, 5], &[]).unwrap();
        assert!(s.iter_from(&snap).eq([(2, &[3][..]), (3, &[4, 5][..])]));
        s.revert_to(&snap);
        assert!(s.iter().eq([(1, &[1, 2][..])]));
        assert_eq!(s.data_len, 2);
        // The room is free again.
        s.push_split(4, &[6], &[]).unwrap();
        assert!(s.iter().eq([(1, &[1, 2][..]), (4, &[6][..])]));
    }

    /// A snapshot taken before a `clear` counts two writes over one byte.
    /// Reverting to it later keeps two newer writes whole: each kept write
    /// still names its own bytes, and the next write lands after them.
    #[test]
    fn a_stale_snapshot_keeps_each_write_with_its_own_bytes() {
        let mut s = Staged::new();
        s.push_split(1, &[], &[]).unwrap();
        s.push_split(1, &[0], &[]).unwrap();
        let stale = s.snapshot();
        s.clear();

        s.push_split(1, &[0xA0], &[]).unwrap();
        s.push_split(0, &[0xB0], &[]).unwrap();
        s.push_split(1, &[0xC0], &[]).unwrap();
        s.revert_to(&stale);
        s.push_split(1, &[0xFF], &[]).unwrap();
        assert!(
            s.iter()
                .eq([(1, &[0xA0][..]), (0, &[0xB0][..]), (1, &[0xFF][..])])
        );
    }

    #[test]
    fn a_snapshot_past_the_end_changes_nothing_and_walks_nothing() {
        let mut s = Staged::new();
        s.push_split(1, &[1], &[]).unwrap();
        s.push_split(2, &[2], &[]).unwrap();
        let late = s.snapshot();
        s.clear();
        s.push_split(3, &[3], &[]).unwrap();
        s.revert_to(&late);
        assert!(s.iter().eq([(3, &[3][..])]));
        assert_eq!(s.iter_from(&late).count(), 0);
    }

    #[test]
    fn debug_lists_the_staged_writes() {
        let mut s = Staged::new();
        s.push_split(7, &[1], &[2]).unwrap();
        assert_eq!(std::format!("{s:?}"), "[(7, [1, 2])]");
    }
}
