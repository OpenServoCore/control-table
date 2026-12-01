# Reading and writing bytes

[`RegisterFile`] gives the cell a memory-like interface for the host side. [`read`](RegisterFile::read) copies the bytes at an address into the caller's buffer. [`write`](RegisterFile::write) checks the bytes, then stores them. A write is refused, and the table is left untouched, in these cases, checked in this order:

1. The span goes past the end of the map ([`Error::OutOfRange`]).
2. The span touches a byte that is not writable, like a read-only field, a skipped field or a reserved tail ([`Error::Access`]).
3. A rule on a field that the span covers fails ([`Error::Validation`]). Enum and `bool` rules run first, then the compare rules, each in address order. The first failure is returned.

A write can start or end in the middle of a field. The rules then check the whole field, with the new bytes on top of the bytes already there. The store works the same way. It loads the field, lays the new bytes over it and stores the field whole.

`read` and `write` move each field of up to 4 bytes with one load or one store of the field's own width. So a host write never splits a field that a typed `get` in another context reads, and the other way around.

The rules run only for the fields a write covers. A rule like `target <= max_ratio` is checked when `target` is written. Writing a lower `max_ratio` later does not check `target` again.

The firmware has a byte method of its own. [`set_bytes`](RegisterFile::set_bytes) stores bytes at an address like the typed `set` stores a value. It skips the access check and the compare rules, and it still refuses a byte that is not a value of its `bool` or enum field. [`check_values`](RegisterFile::check_values) is that check alone, on bytes that are not in a table yet, like an image read back from flash.

[`span`](RegisterFile::span) returns a bounds-checked raw pointer to the bytes at an address, for DMA or for a copy that the caller arranges. Reading through it is `unsafe`, and its rule is in [Design choices](#fast-paths-with-a-manual-rule).

The `_split` methods ([`write_split`](RegisterFile::write_split), [`stage_split`](RegisterFile::stage_split)) take the source bytes in two pieces, `head` then `tail`. The bytes come in two pieces when a message read out of a ring buffer wraps around the end. [`check_split`](RegisterFile::check_split) and [`store_split`](RegisterFile::store_split) are the two halves of `write_split`, for when the caller needs to do something between the check and the store. `store_split` is `unsafe`. It stores with fewer instructions than `write`, and it has a rule the caller keeps (see [Design choices](#fast-paths-with-a-manual-rule)).
