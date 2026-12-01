# Laying out a table

- Put `#[repr(C)]` on every block, section and table. Put `#[repr(u8)]` and `#[derive(Copy, Clone)]` on every enum.
- Leave no padding. Order the fields so each one is naturally aligned, or fill the gaps with reserved fields like `_rsvd: [u8; 3]` marked `#[ct_field(skip)]`. The derives refuse padding because the host can read every byte, and padding bytes are not initialized.
- For room to grow, give a section a `size` larger than its blocks, and fill the rest with a `#[ct_section(skip)]` tail array. The table works the same way with `#[ct_table(skip)]`. A skipped field is an integer or an array of integers, like `[u8; 6]`.
- Put each section struct in its own module, named after the table field that holds it, next to the table. The Table derive re-exports `<field>::addr` and `<field>::field` from there.
- A block can be anywhere in the same crate as its section, in any order. A section names a block type by a plain path, like `Limits` or `blocks::Limits`.
- Put one table in a module. The Table derive adds an `addr` and a `field` module next to it.
- Addresses are `u16`, so a table holds at most 65535 bytes.

A block field can be an integer (`u8` to `u128`, `i8` to `i128`), `f32`, `f64`, `bool`, an [`Enum`] type, a `Flags` type, or an array of those. `usize` and `isize` are refused, since their size differs between the device and the host that exports the table. The fields that the firmware shares between contexts are best kept at 4 bytes or less, since those are the ones that move whole (see [What a reader sees](#what-a-reader-sees)).
