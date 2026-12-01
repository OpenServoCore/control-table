use crate::Error;
use core::marker::PhantomData;

/// Bytes of staged data a [`StagedWrites`] holds, summed over its writes.
///
/// It must hold the largest single write you stage. 256 by default. Set it
/// with the `CONTROL_TABLE_STAGE_DATA_CAP` environment variable at build time
/// (see [Build-time settings](crate#build-time-settings)).
pub const STAGE_DATA_CAP: usize = env_usize(option_env!("CONTROL_TABLE_STAGE_DATA_CAP"), 256);

/// Number of staged writes a [`StagedWrites`] holds.
///
/// 16 by default. Set it with the `CONTROL_TABLE_STAGE_ENTRY_CAP` environment
/// variable at build time (see
/// [Build-time settings](crate#build-time-settings)).
pub const STAGE_ENTRY_CAP: usize = env_usize(option_env!("CONTROL_TABLE_STAGE_ENTRY_CAP"), 16);

const fn env_usize(value: Option<&'static str>, default: usize) -> usize {
    match value {
        Some(s) => parse_usize(s),
        None => default,
    }
}

const fn parse_usize(s: &str) -> usize {
    let bytes = s.as_bytes();
    let mut n: usize = 0;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        assert!(
            b >= b'0' && b <= b'9',
            "CONTROL_TABLE_STAGE_* must be a decimal integer",
        );
        n = n * 10 + (b - b'0') as usize;
        i += 1;
    }
    n
}

#[derive(Copy, Clone)]
pub(crate) struct StagedEntry {
    addr: u16,
    len: u16,
    data_off: u16,
}

/// A point in a [`StagedWrites`] buffer, from [`StagedWrites::snapshot`].
///
/// Pass it to [`revert_to`](StagedWrites::revert_to) to drop the writes staged
/// after it, or to [`iter_from`](StagedWrites::iter_from) to walk them. You
/// can hold several at once, for example one per nested message.
///
/// A snapshot belongs to the buffer it came from, and it goes stale once that
/// buffer is reverted or cleared to a point before it.
#[derive(Copy, Clone)]
pub struct Snapshot {
    pub(crate) data: u16,
    pub(crate) entries: u16,
}

#[cfg(test)]
impl Snapshot {
    /// Start-of-buffer snapshot: `iter_from(&ZERO)` walks every staged entry.
    pub(crate) const ZERO: Snapshot = Snapshot {
        data: 0,
        entries: 0,
    };
}

/// A fixed-size buffer of writes that passed their checks and wait for a
/// commit.
///
/// Fill it with [`RegisterFile::stage`](crate::RegisterFile::stage) and store
/// it with [`RegisterFile::commit_staged`](crate::RegisterFile::commit_staged).
/// It holds up to [`STAGE_ENTRY_CAP`] writes and [`STAGE_DATA_CAP`] bytes in
/// all. It is plain data with no reference to a table, so you can keep it in a
/// `static` or on the stack. See [Staged writes](crate#staged-writes).
///
/// `M` is the type of the table it was staged on, usually the generated
/// `<Table>Cell`. Only that table type can stage into it and commit it, and
/// only its `stage` methods add to it, after their checks.
pub struct StagedWrites<M: ?Sized> {
    pub(crate) data: heapless::Vec<u8, STAGE_DATA_CAP>,
    pub(crate) entries: heapless::Vec<StagedEntry, STAGE_ENTRY_CAP>,
    _table: PhantomData<fn(&M)>,
}

impl<M: ?Sized> StagedWrites<M> {
    /// Returns an empty buffer.
    pub const fn new() -> Self {
        Self {
            data: heapless::Vec::new(),
            entries: heapless::Vec::new(),
            _table: PhantomData,
        }
    }

    /// Drops every staged write.
    pub fn clear(&mut self) {
        self.data.clear();
        self.entries.clear();
    }

    /// Returns `true` when nothing is staged.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Marks the current end of the buffer, for a later
    /// [`revert_to`](Self::revert_to) or [`iter_from`](Self::iter_from).
    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            data: self.data.len() as u16,
            entries: self.entries.len() as u16,
        }
    }

    /// Drops every write staged after `snap` was taken.
    ///
    /// The writes staged before it stay. A snapshot past the current end
    /// changes nothing.
    pub fn revert_to(&mut self, snap: &Snapshot) {
        self.data.truncate(snap.data as usize);
        self.entries.truncate(snap.entries as usize);
    }

    // One staged write at `addr`, without any check: `stage_split` checks
    // first. `StagingFull` when the bytes or one more write do not fit, and
    // nothing is staged then.
    pub(crate) fn push(&mut self, addr: u16, src: &[u8]) -> Result<(), Error> {
        self.push_split(addr, src, &[])
    }

    // As `push`, `tail` right after `head`.
    pub(crate) fn push_split(&mut self, addr: u16, head: &[u8], tail: &[u8]) -> Result<(), Error> {
        let data_off = self.data.len();
        let total = head.len() + tail.len();
        if data_off + total > STAGE_DATA_CAP || self.entries.is_full() {
            return Err(Error::StagingFull);
        }
        // SAFETY: the check above leaves room for `total` bytes past
        // `data_off` and for one entry; the copies write exactly those bytes
        // before the length covers them.
        unsafe {
            let dst = self.data.as_mut_ptr().add(data_off);
            copy_bytes(dst, head);
            copy_bytes(dst.add(head.len()), tail);
            self.data.set_len(data_off + total);
            self.entries.push_unchecked(StagedEntry {
                addr,
                len: total as u16,
                data_off: data_off as u16,
            });
        }
        Ok(())
    }

    /// Returns every staged write as `(addr, bytes)`, oldest first.
    pub fn iter_all(&self) -> impl Iterator<Item = (u16, &[u8])> + '_ {
        // `get` keeps the walk free of a panic path; every entry's range is
        // inside `data` by construction.
        self.entries.iter().map(|e| {
            let lo = e.data_off as usize;
            let hi = lo + e.len as usize;
            (e.addr, self.data.get(lo..hi).unwrap_or(&[]))
        })
    }

    /// Returns the writes staged after `snap` as `(addr, bytes)`, oldest
    /// first.
    ///
    /// # Panics
    ///
    /// When `snap` is past the current end of the buffer. That happens when
    /// the buffer was reverted or cleared to a point before `snap`.
    pub fn iter_from(&self, snap: &Snapshot) -> impl Iterator<Item = (u16, &[u8])> + '_ {
        self.entries[snap.entries as usize..].iter().map(|e| {
            let lo = e.data_off as usize;
            let hi = lo + e.len as usize;
            (e.addr, &self.data[lo..hi])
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

impl<M: ?Sized> Default for StagedWrites<M> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn push_split_lands_contiguously_and_rejects_whole() {
        let mut s = StagedWrites::<()>::new();
        s.push_split(7, &[1, 2, 3], &[4, 5]).unwrap();
        s.push(9, &[6]).unwrap();
        assert!(s.iter_all().eq([(7, &[1, 2, 3, 4, 5][..]), (9, &[6][..])]));

        let fill = [0u8; STAGE_DATA_CAP];
        let room = STAGE_DATA_CAP - 6;
        assert_eq!(
            s.push_split(1, &fill[..room], &[0]),
            Err(Error::StagingFull)
        );
        assert_eq!(s.snapshot().data, 6, "a rejected push stages no byte");
        s.push_split(1, &fill[..room - 1], &[0]).unwrap();
        assert_eq!(s.snapshot().data as usize, STAGE_DATA_CAP);
    }

    #[test]
    fn entry_cap_rejects_with_nothing_staged() {
        let mut s = StagedWrites::<()>::new();
        for a in 0..STAGE_ENTRY_CAP as u16 {
            s.push(a, &[1]).unwrap();
        }
        let before = s.snapshot();
        assert_eq!(s.push_split(0, &[2], &[3]), Err(Error::StagingFull));
        let after = s.snapshot();
        assert_eq!((after.data, after.entries), (before.data, before.entries));
    }
}
