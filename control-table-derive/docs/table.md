Derives a table from a `#[repr(C)]` struct of sections, and the cell that shares it.

```rust
use control_table::{Block, RegisterFile, RegisterMap, Table};

#[repr(C)]
#[derive(Block)]
pub struct Ident {
    pub id: u8,
    pub spare: u8,
}

#[repr(C)]
#[derive(Block)]
pub struct Goal {
    pub target: u16,
}

mod config {
    use super::Ident;
    use control_table::Section;

    #[repr(C)]
    #[derive(Section)]
    #[ct_section(base = 0, size = 4)]
    pub struct Config {
        pub ident: Ident,
        #[ct_section(skip)]
        pub _rsvd: [u8; 2],
    }
}

mod control {
    use super::Goal;
    use control_table::Section;

    #[repr(C)]
    #[derive(Section)]
    #[ct_section(base = 4, size = 2)]
    pub struct Control {
        pub goal: Goal,
    }
}

#[repr(C)]
#[derive(Table)]
#[ct_table(size = 8)]
pub struct Regs {
    pub config: config::Config,
    pub control: control::Control,
    #[ct_table(skip)]
    pub _rsvd: [u8; 2],
}

static REGS: RegsCell = RegsCell::new();

fn main() {
    assert_eq!(<RegsCell as RegisterMap>::SIZE, 8);
    assert_eq!(addr::control::goal::TARGET, 4);
    REGS.write(addr::control::goal::TARGET, &500u16.to_le_bytes()).unwrap();
    assert_eq!(REGS.get(field::control::goal::TARGET), 500);
    assert_eq!(Regs::FIELDS.len(), 3);
}
```

# Requirements

- A struct with named fields and `#[repr(C)]`.
- Each field is a type with `#[derive(Section)]`, or is marked `#[ct_table(skip)]`.
- No padding, and the struct size equals `size`. Addresses are `u16`, so `size` is at most 65535.
- Each section's `base` equals its byte offset in the table.
- Each section's module is named after its field and is reachable from the table's module (see `Section`).
- At most 255 compare rules and 255 enum and `bool` bytes in the whole table. Each element of a `bool` or enum array counts as one byte. Each host-writable `Flags` field, or element of a `Flags` array, counts as one compare rule.
- Every compare against another field (`le = &addr` and the like) names one field of the guarded field's width, and every `off_pair` partner is one field of the guarded field's width.
- The target has `AtomicU16` and `AtomicU32`, aligned like `u16` and `u32`.

# Table attribute `#[ct_table(...)]`

| Key | Meaning |
|-----|---------|
| `size = BYTES` | Required. The size of the register map in bytes. It must equal the struct size. |

# Field attribute `#[ct_table(skip)]`

The field is reserved bytes, not a section. The host cannot write it. Its type is an integer or an array of integers.

# What it generates

For a table struct `Regs`, on `Regs` itself (the plain table):

- `const fn new()`.
- `fn as_bytes(&self) -> &[u8; SIZE]`, the register map as bytes.
- `fn share(&mut self) -> &RegsCell`, the table as a cell for as long as the exclusive borrow lasts, for the `RegisterFile` byte methods.
- `fn run_hooks<H>(&self, addr: u16, len: u16, hooks: &mut H)`. It calls the hook of every hooked field that overlaps `[addr, addr + len)`, with the field's current value. `H` implements the hook traits of every block in the table.
- `const FIELDS: &[FieldDesc]`, the descriptor of every field that is not skipped, with table addresses, in address order. `RegisterMap::FIELDS` on the cell is the same list.

`pub struct RegsCell`, a `#[repr(transparent)]` wrapper around `UnsafeCell<Regs>`. It is `Sync`, so it can go in a `static`. It has:

- `const fn new()` and `const fn from_table(table: Regs)`.
- `fn get_mut(&mut self) -> &mut Regs` and `fn into_inner(self) -> Regs`.
- `fn get<S, T, R>(&self, field: Field<S, T, R>) -> T` and `fn set<S, T, R>(&self, field: Field<S, T, R>, value: T)`, where `S: SectionOf<Regs>` and `R: Scalar`. `R` is the type the table holds and `T` the type the caller gets and gives. They are the same type for every field except one with `as = T`, where `get` needs `T: From<R>` and `set` needs `R: From<T>`. Each is one atomic load or store of the whole field. `set` runs none of the host's checks.
- `fn get_elems<S, T, R, const N: usize>(&self, field: Field<S, [T; N], [R; N]>, first: usize, dst: &mut [T]) -> usize` and `fn set_elems<S, T, R, const N: usize>(&self, field: Field<S, [T; N], [R; N]>, first: usize, src: &[T]) -> usize`, with the bounds of `get` and `set` (and `T: Copy` for `set_elems`). They copy elements of an array field from element `first` on, to or from the slice, with one atomic load or store per element in address order. The copy stops at the end of the slice or of the array, whichever comes first, and the count copied is returned. A `first` at or past `N` copies nothing. `set_elems` runs none of the host's checks.
- `fn as_ptr(&self) -> *mut Regs`, for DMA or raw access. Access through it is `unsafe`, and the crate docs give its rules.
- `fn run_hooks<H>(&self, addr: u16, len: u16, hooks: &mut H)`, like the one on `Regs`, which loads each hooked field with loads of the field's own width.
- An impl of `RegisterMap`, so it has the `RegisterFile` byte methods.

Next to the table:

- `pub mod addr`, which re-exports each section's `addr` module under the section's field name, like `addr::config::ident::ID`.
- `pub mod field`, which re-exports each section's `field` module the same way, like `field::config::ident::ID`.
- An `unsafe impl SectionOf<Regs>` for each section type, after the build checks that the section sits at its `base`.

# Compile errors

- The struct has no `#[repr(C)]`, or has `#[repr(packed)]` or another repr.
- The type is not a struct with named fields.
- `size` is missing, or a key is unknown.
- The struct size is not `size` ("Table struct size does not equal its `size`"), or the struct has padding ("Table struct has repr(C) padding").
- A field type is not a `Section` (E0277, "`Config` is not a section").
- A section's `base` is not its offset ("section base must equal its byte offset in the table").
- A section goes past the end of the table ("section extends past the table end"), or two sections overlap ("sections overlap within the table").
- More than 255 compare rules ("rule index must fit a u8").
- More than 255 enum and `bool` bytes ("more than 255 host-writable bool or enum bytes: each one, array elements included, takes one of the table's 255 allowed rules").
- A compare against a field of another width ("a compare rule's register side is not one field of the guarded field's width"), or an `off_pair` partner of another width ("an off-pair rule's partner is not one field of the guarded field's width").
- A target where `AtomicU16` or `AtomicU32` is aligned unlike `u16` or `u32` ("the shared cell needs AtomicU16 and AtomicU32 aligned like u16 and u32 on this target").

Using the cell wrong fails to compile too:

- `get` or `set` with the token of a field wider than 4 bytes (E0277, "the trait bound `u64: Scalar` is not satisfied").
- A token from another table (E0277, "the trait bound `Config: SectionOf<other::Other>` is not satisfied").
- Writes staged on another table's cell (E0308, "expected `&mut StagedWrites<RegsCell, _, _>`, found `&mut StagedWrites<OtherCell>`").
- `store_split` outside an `unsafe` block (E0133, "call to unsafe function `store_split` is unsafe and requires unsafe block").
- A hand-made token (E0133, "call to unsafe function `control_table::Field::<S, T, R>::new` is unsafe and requires unsafe block").
- A hand-written `impl RegisterMap` (E0200, "the trait `RegisterMap` requires an `unsafe impl` declaration").
