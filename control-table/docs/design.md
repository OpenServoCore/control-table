# Design choices

This crate is built for small chips that run a fast control loop. Therefore no call takes a lock, masks interrupts or waits, and a typed field access compiles to one load or one store. The rest of this section is the contract that comes out of that choice. Every safe method on the cell can be called from any context, interrupt handlers included.

## What a reader sees

The cell moves every field of 1, 2 or 4 bytes with one atomic load or one atomic store of the field's own width. That holds for `get` and `set`, for each element that `get_elems` and `set_elems` move, and for the byte methods `read`, `write`, `write_split` and `commit_staged`. So a reader that interrupts a writer sees each such field either all old or all new. Two fields can come from different moments, for example when a write happens between the reader's two loads. An array moves one element at a time. A field wider than 4 bytes, like a `u64`, moves in 4-byte pieces, so a reader can see it half written.

The loads and stores are `Relaxed` atomics, and there are no fences. Each field still moves whole on a chip with more than one core. However, they put no order between two fields.

## What the types refuse

Safe code cannot do any of these. Each one fails to compile or fails the build:

- Hold a reference into a shared table. The cell hands out none, so no `&` can point at memory that another context changes.
- Keep the bytes from `read` across a write. `read` copies them into the caller's buffer.
- Put a byte that is not one of its values into a `bool` or enum field, or into an element of a `bool` or enum array. Every safe byte method runs the field's rule first, and `set` takes a value of the field's type.
- Use a field type that is not a primitive, an [`Enum`] type or a `Flags` type. The Block derive refuses it. The `Flags` derive checks that every bit pattern of its type is a valid value. An `as = Type` field keeps the integer in the table, so the table never holds the packed type.
- Commit writes staged on one table type to another table type.
- Use a field token on a table that does not hold its section.
- Call `get` or `set` with a field wider than 4 bytes.
- Write a layout or an enum description by hand. [`RegisterMap`], [`Scalar`] and [`SectionOf`] are `unsafe` traits, and only the derives implement them.
- Compare a field against another field (`le = &addr`, and the like) that is not one field of the same width. The Table derive fails the build.

## Fast paths with a manual rule

In a few places Rust's types cannot express a fast path that firmware needs. There the crate keeps the fast path, marks it `unsafe` and documents the rule. The compiler cannot check these rules. This is the full list:

- [`RegisterFile::store_split`] stores bytes without any check, with one store per naturally aligned unit of 1, 2 or 4 bytes. That takes fewer instructions than the store in `write`, which goes field by field. The caller passes only bytes that passed [`RegisterFile::check_split`] at the same address on the same table type and have not changed since. The caller uses it only where a typed access of another width cannot overlap one of its stores. A 4-byte store can cover two 2-byte fields, and a 1-byte store can cover part of a wider field. On a single-core chip this holds, since each unit is one store instruction and an interrupt cannot split an instruction. Rust's memory model does not cover this case, so it is a rule about the machine.
- [`RegisterFile::stage_split_unchecked`] stages bytes without any check, for firmware that ran `check_split` on a frame and decides afterwards whether to store or to stage it. The caller passes only bytes that passed `check_split` at the same address on the same table type and have not changed since.
- The cell's `as_ptr` and [`RegisterMap::base`] return a raw pointer to the table. The caller makes a reference into the table, shared or `&mut`, only while no other context can touch it, for example before interrupts are on. It never stores a byte that is not one of the values of its `bool` or enum field. It loads or stores a field that another context can access with one access of that field's width, like `AtomicU16::from_ptr(p).load(Ordering::Relaxed)`.
- [`RegisterFile::span`] returns a raw pointer to a run of bytes. The caller reads it with DMA or with one load per field, and never turns it into a slice while a store can happen.
- The [`units`] module has the `unsafe` pieces of a copy with one access per naturally aligned unit, for code that reads a span with the CPU. [`units::unit_width`] gives the width of the unit at an address, and [`units::load_unit`] loads one unit with one volatile load. `store_split` stores with the same units. A field of 1, 2 or 4 bytes that is naturally aligned and lies wholly inside the copy is then read or stored whole, against an interrupt handler on the same core. Nothing holds against a second core, or against a writer that stores a field in pieces. The module docs give the full rule.
- [`RegisterMap`], [`Scalar`] and [`SectionOf`] are `unsafe` traits, and so are the hidden traits that the derives implement. [`Field`]'s constructor and the functions in the hidden `__private` module that read or write table bytes are `unsafe fn`. The checks and the typed access trust what these say. They are for the derives' generated code only, so no other code implements or calls them.

## Rules about meaning

The last rules are about what the values mean. Nothing checks them, and getting one wrong gives a wrong value, never undefined behavior.

- When two contexts store the same field, the last store wins.
- `get` followed by `set` is two steps, and a store from another context between them is lost. Many small chips have no compare-and-swap, so the crate has no `update` method. The caller keeps each field's read-modify-write in one context, or guards it with its own lock.
- A host write that covers part of a 2 or 4 byte field is two steps too. `write` loads the field, lays the new bytes over it and stores it whole.
- A compare rule between two fields, like `target <= max`, is checked only when its own field is written. It is not checked again when the other field changes, and not at `commit_staged`. So the pair can end up breaking the rule.
- A typed `set` runs no host rule. The firmware can set a read-only field, or a value past a compare bound.
- A value that spans several fields, like a position and the time it was taken, needs a sequence count or an ownership rule that the caller provides.
- The crate calls no hook by itself. The caller calls `run_hooks` after a write or a commit.

## Limits

- Each host-writable `bool` or enum byte uses one of the table's 255 enum rule slots, so an array of them uses one per element. Compare rules have their own 255 slots, and each host-writable `Flags` field, or element of a `Flags` array, uses one of them. A table that needs more fails the build. A set of flags is best held in a `Flags` type or in one integer field with `bits`, rather than in an array of `bool`, since either takes one compare rule.
- A `Flags` type is 1, 2 or 4 bytes. The `as` option works on `u8`, `u16`, `u32`, `i8`, `i16` and `i32` fields and arrays of them.
- The cell needs 32-bit atomic load and store on the target, with `AtomicU16` and `AtomicU32` aligned like `u16` and `u32`. The Table derive checks the alignment at build time. A target without 32-bit atomics, like AVR or MSP430, cannot build the crate.
