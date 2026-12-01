//! Derive macros for the [control-table](https://github.com/OpenServoCore/control-table) crate.
//!
//! Do not depend on this crate directly. `control-table` re-exports all four
//! macros (`Block`, `Enum`, `Section`, `Table`), and the code they generate
//! refers to `::control_table`. The crate-level docs of `control-table`
//! explain the model and how the pieces fit together. The docs here are the
//! reference for each macro's attributes and errors.

use proc_macro::TokenStream;
use syn::{DeriveInput, parse_macro_input};

mod block;
mod common;
mod enums;
mod section;
mod table;

/// Derives a block from a `#[repr(C)]` struct of fields.
///
/// A block groups fields that belong together. Blocks go inside a section
/// (see `Section`), and the field addresses come out of the section's `addr`
/// module.
///
/// ```
/// use control_table::{Block, Enum, Error, RegisterFile, Table, ValidationKind};
///
/// #[repr(u8)]
/// #[derive(Copy, Clone, Enum)]
/// pub enum Mode {
///     Idle = 0,
///     Run = 1,
/// }
///
/// #[repr(C)]
/// #[derive(Block)]
/// pub struct Motor {
///     #[ct_field(access = ro)]
///     pub model: u16,
///     #[ct_field(within = (-100i16, 100i16))]
///     pub trim: i16,
///     #[ct_field(le = 100u8)]
///     pub max_ratio: u8,
///     // A compare against another field: ratio <= max_ratio.
///     #[ct_field(le = &motor::addr::motor::MAX_RATIO)]
///     pub ratio: u8,
///     pub mode: Mode,
///     pub enabled: bool,
///     #[ct_field(bits = 0x0Fu8)]
///     pub flags: u8,
///     #[ct_field(skip)]
///     pub _rsvd: [u8; 3],
/// }
///
/// mod motor {
///     use super::Motor;
///     use control_table::Section;
///
///     #[repr(C)]
///     #[derive(Section)]
///     #[ct_section(base = 0, size = 12)]
///     pub struct MotorSection {
///         pub motor: Motor,
///     }
/// }
///
/// #[repr(C)]
/// #[derive(Table)]
/// #[ct_table(size = 12)]
/// pub struct Regs {
///     pub motor: motor::MotorSection,
/// }
///
/// fn main() {
///     use addr::motor::motor as a;
///     let regs = RegsCell::new();
///     let refused = Err(Error::ValidationError(ValidationKind::Compare));
///
///     assert_eq!(regs.write(a::TRIM, &(-100i16).to_le_bytes()), Ok(()));
///     assert_eq!(regs.write(a::TRIM, &101i16.to_le_bytes()), refused);
///
///     regs.write(a::MAX_RATIO, &[50]).unwrap();
///     assert_eq!(regs.write(a::RATIO, &[50]), Ok(()));
///     assert_eq!(regs.write(a::RATIO, &[51]), refused);
///
///     assert_eq!(regs.write(a::FLAGS, &[0x10]), refused);
///     assert_eq!(
///         regs.write(a::MODE, &[2]),
///         Err(Error::ValidationError(ValidationKind::Enum))
///     );
///     assert_eq!(regs.write(a::MODEL, &[1, 0]), Err(Error::AccessError));
/// }
/// ```
///
/// # Requirements
///
/// - A struct with named fields and `#[repr(C)]`. `#[repr(align(N))]` may
///   be added. `#[repr(packed)]` and other reprs are refused.
/// - No padding. The field sizes must add up to the struct size. Order the
///   fields so each is naturally aligned, or fill gaps with `#[ct_field(skip)]`
///   reserved fields.
/// - Each field is an integer (`u8` to `u128`, `i8` to `i128`, `usize`,
///   `isize`), `f32`, `f64`, `bool`, a type with `#[derive(Enum)]`, or an
///   array of those.
/// - The struct name is unique in the crate. The derive defines a hidden
///   `#[macro_export]` macro named after the crate and the struct.
///
/// # Field attribute `#[ct_field(...)]`
///
/// Keys are separated by commas, as in `#[ct_field(ge = 1u8, le = 9u8)]`.
///
/// | Key | Meaning |
/// |-----|---------|
/// | `access = rw` | The host can read and write the field. This is the default. |
/// | `access = ro` | The host can read the field but not write it. A read-only field takes no compare keys. |
/// | `skip` | The bytes are not a field. They get no address constant, no descriptor and no rules, and the host cannot write them. The host can still read them. Use it for reserved bytes. |
/// | `lt = V`, `le = V`, `gt = V`, `ge = V`, `eq = V`, `ne = V` | A compare rule, `field < V`, `field <= V` and so on. |
/// | `bits = M` | Every bit set in the field must also be set in the mask `M`. |
/// | `max_ones = N` | At most `N` bits of the field are set. |
/// | `within = (LO, HI)` | `LO <= field <= HI`, as one rule. `LO` and `HI` each follow the rules for `V`. A constant must fit in `i16`, or the build fails. |
/// | `abs` | Every compare on the field uses absolute values on both sides, so `le = 5i8, abs` means `-5 <= field <= 5`. It works on signed fields only and has no effect on an unsigned one. It cannot be used with `within`. |
/// | `off_pair` | Every compare on the field also passes while this field and its partner both read 0. The partner is the other half of the pair aligned to twice the field width, at address `addr ^ width`. Use it for a pair of limits where both 0 means "off". |
/// | `hook = method` | Call `method` of the block's hook trait when a write covers the field. Needs `#[ct_block(hooks = Trait)]`. |
/// | `hook = Trait::method` | The same, with the trait named in place. |
///
/// The right side `V` of a compare is one of these:
///
/// - A constant expression, like `100u8`, `-5i8` or `MAX_RATIO`. It is cast
///   to `i32`. Give a literal the field's type so the cast keeps its value.
/// - A reference to another field's address constant, like
///   `&config::addr::limits::MAX_RATIO`. The rule then compares against that
///   field's current value. That field is read with this field's width and
///   sign. The derive does not check that the types match, so give both
///   fields the same type.
///
/// More rules:
///
/// - Compare keys (`lt` to `within`) work on `u8`, `u16`, `i8`, `i16` and
///   `i32` fields only, and only on `rw` fields.
/// - A field can carry several compare keys. Each one is a separate rule,
///   and all must pass.
/// - A `bool` field only takes 0 or 1, and an `Enum` field only takes its
///   variants. The derive adds these rules on its own for `rw` fields. An
///   array of `bool` or of an enum gets no such rule.
/// - The field's descriptor takes `min` and `max` from compares with a
///   constant on the right. `gt` and `lt` are turned into inclusive bounds.
///   Only one constant bound per side is allowed, so `le = 10u8, lt = 20u8`
///   on one field is an error.
///
/// # Block attribute `#[ct_block(...)]`
///
/// | Key | Meaning |
/// |-----|---------|
/// | `hooks = Trait` | The trait whose methods `hook = method` names. |
///
/// A hook method takes `&mut self` and the field's value, as in
/// `fn on_mode(&mut self, v: Mode)`. The value is passed by copy, so the
/// field type must be `Copy`. The section and the table that hold a hooked
/// block also need `hooks = Trait` (see `Section`).
///
/// # What it generates
///
/// - `const CT_SIZE: u16`, the size of the block in bytes.
/// - `const fn new()`. Integers start at 0, `bool` at `false`, floats at
///   0.0, arrays element by element, and any other type at its own
///   `new()`. For an `Enum` type that is its default variant.
/// - `fn dispatch_events<H>(&self, abs_addr: u16, len: u16, block_base: u16, hooks: &mut H)`.
///   It calls the hook of every hooked field that overlaps
///   `[abs_addr, abs_addr + len)`, with the block starting at `block_base`.
///   The section's `dispatch_events` calls it, so you normally call the
///   table's instead.
/// - The field address constants, which appear in the section's `addr`
///   module. Each is the field name in upper case, like `MAX_RATIO`.
/// - Hidden constants (`CT_WRITABLE`, `CT_CMP_RULES`, `CT_ALLOWED_RULES`,
///   `CT_FIELDS`) and a hidden macro that the `Section` derive reads.
///
/// # Compile errors
///
/// - The struct has no `#[repr(C)]`, or has `#[repr(packed)]` or another
///   repr.
/// - The type is not a struct with named fields.
/// - The struct has padding ("Block struct has repr(C) padding").
/// - A field type has no `#[derive(Enum)]` ("does not expose an `ALLOWED`
///   discriminant slice").
/// - A compare key on a `skip` or `ro` field, or on a type other than `u8`,
///   `u16`, `i8`, `i16`, `i32`.
/// - Two constant bounds on the same side of one field.
/// - `within` without a `(lo, hi)` pair, `within` with `abs`, or a `within`
///   constant outside `i16`.
/// - `off_pair` on a field without compare keys.
/// - `hook = method` without `#[ct_block(hooks = ...)]`.
/// - `access = reserved` (use `skip`), an unknown `access` value, or an
///   unknown key.
#[proc_macro_derive(Block, attributes(ct_field, ct_block))]
pub fn derive_block(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    block::expand(&input)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// Derives the list of valid values for a `#[repr(u8)]` enum.
///
/// A block field of this type only takes a byte that is one of the variants.
/// Any other byte is refused with `ValidationKind::Enum`.
///
/// ```
/// use control_table::{Enum, HasAllowed};
///
/// #[repr(u8)]
/// #[derive(Copy, Clone, Default, Enum)]
/// pub enum Mode {
///     Off = 0,
///     #[default]
///     Hold = 2,
///     Run = 5,
/// }
///
/// assert_eq!(Mode::ALLOWED, &[0, 2, 5]);
/// assert_eq!(<Mode as HasAllowed>::VARIANTS[1].name, "Hold");
/// assert!(matches!(Mode::new(), Mode::Hold));
/// ```
///
/// # Requirements
///
/// - An enum with `#[repr(u8)]`. No other repr is accepted.
/// - Unit variants only. Discriminants can be written out or left to count
///   up from 0.
///
/// I also derive `Copy` and `Clone`, so typed reads like
/// `regs.with(|t| t.config.mode)` can return the value.
///
/// # Attributes
///
/// `#[ct_enum]` is reserved. The derive accepts it and reads no options from
/// it.
///
/// If the enum also derives `Default` and marks a variant `#[default]`,
/// `new()` returns that variant.
///
/// # What it generates
///
/// - `const ALLOWED: &[u8]`, the discriminant of every variant in
///   declaration order.
/// - An impl of `control_table::HasAllowed`, with `ALLOWED` and `VARIANTS`
///   (the name and value of every variant, for descriptors).
/// - `const fn new()`, which returns the `#[default]` variant, or the first
///   variant when none is marked. An enum with no variants gets no `new()`.
///
/// # Compile errors
///
/// - No `#[repr(u8)]`, or another repr like `u16` or `i8`.
/// - The type is not an enum.
/// - A variant has fields.
#[proc_macro_derive(Enum, attributes(ct_enum))]
pub fn derive_enum(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    enums::expand(&input)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// Derives a section from a `#[repr(C)]` struct of blocks.
///
/// ```
/// use control_table::{Block, Table};
///
/// #[repr(C)]
/// #[derive(Block)]
/// pub struct Ident {
///     #[ct_field(access = ro)]
///     pub model: u16,
///     pub id: u8,
///     pub spare: u8,
/// }
///
/// // The module is named after the table field that holds the section.
/// mod config {
///     use super::Ident;
///     use control_table::Section;
///
///     #[repr(C)]
///     #[derive(Section)]
///     #[ct_section(base = 0x0000, size = 16)]
///     pub struct Config {
///         pub ident: Ident,
///         // Room to grow, not writable.
///         #[ct_section(skip)]
///         pub _rsvd: [u8; 12],
///     }
/// }
///
/// #[repr(C)]
/// #[derive(Table)]
/// #[ct_table(size = 16)]
/// pub struct Regs {
///     pub config: config::Config,
/// }
///
/// fn main() {
///     assert_eq!(config::Config::BASE, 0);
///     assert_eq!(config::Config::SECTION_SIZE, 16);
///     assert_eq!(config::addr::ident::ID, 2);
///     assert_eq!(addr::config::ident::ID, 2);
/// }
/// ```
///
/// # Requirements
///
/// - A struct with named fields and `#[repr(C)]`.
/// - Each field is a type with `#[derive(Block)]`, written as a plain path,
///   or is marked `#[ct_section(skip)]`.
/// - No padding, and the struct size equals `size`.
/// - The section is in its own module, named after the table field that holds
///   it and reachable from the table's module. The derive puts an `addr`
///   module next to the struct, and the `Table` derive re-exports it from
///   there.
/// - Each block type is in scope in that module by its bare name, for
///   example through `use super::Ident;`.
///
/// # Section attribute `#[ct_section(...)]`
///
/// | Key | Meaning |
/// |-----|---------|
/// | `base = ADDR` | Required. The address of the section's first byte. The `Table` derive checks that it equals the section's offset in the table. |
/// | `size = BYTES` | Required. The size of the section in bytes. It must equal the struct size. |
/// | `hooks = Trait` | Required when a block in the section has hooks. It bounds the hooks type of `dispatch_events`. It takes one trait, so blocks with different hook traits need one trait that has them all as supertraits. |
///
/// # Field attribute `#[ct_section(skip)]`
///
/// The field is reserved bytes, not a block. It gets no addresses and the host
/// cannot write it. Use it to fill the section up to `size`.
///
/// # What it generates
///
/// - `const BASE: u16` and `const SECTION_SIZE: u16`, from the attribute.
/// - `const fn new()`, which calls `new()` on each block.
/// - `fn dispatch_events<H>(&self, abs_addr: u16, len: u16, hooks: &mut H)`,
///   which forwards to each block. The table's `dispatch_events` calls it.
/// - `pub mod addr` next to the struct, with one module per block field.
///   Each holds a `u16` constant per field of the block, like
///   `config::addr::ident::ID`. The values are table addresses.
/// - Hidden items named `CT_*_ABS` that the `Table` derive reads.
///
/// # Compile errors
///
/// - The struct has no `#[repr(C)]`, or has `#[repr(packed)]` or another
///   repr.
/// - The type is not a struct with named fields.
/// - `base` or `size` is missing, or a key is unknown.
/// - The struct size is not `size` ("Section struct size does not equal its
///   declared section budget").
/// - The struct has padding.
/// - A field type is not a plain path, or is not a `Block`.
#[proc_macro_derive(Section, attributes(ct_section))]
pub fn derive_section(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    section::expand(&input)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// Derives a table from a `#[repr(C)]` struct of sections, and the cell that
/// holds it.
///
/// ```
/// use control_table::{Block, RegisterFile, RegisterMap, Table};
///
/// #[repr(C)]
/// #[derive(Block)]
/// pub struct Ident {
///     pub id: u8,
///     pub spare: u8,
/// }
///
/// #[repr(C)]
/// #[derive(Block)]
/// pub struct Goal {
///     pub target: u16,
/// }
///
/// mod config {
///     use super::Ident;
///     use control_table::Section;
///
///     #[repr(C)]
///     #[derive(Section)]
///     #[ct_section(base = 0, size = 4)]
///     pub struct Config {
///         pub ident: Ident,
///         #[ct_section(skip)]
///         pub _rsvd: [u8; 2],
///     }
/// }
///
/// mod control {
///     use super::Goal;
///     use control_table::Section;
///
///     #[repr(C)]
///     #[derive(Section)]
///     #[ct_section(base = 4, size = 2)]
///     pub struct Control {
///         pub goal: Goal,
///     }
/// }
///
/// #[repr(C)]
/// #[derive(Table)]
/// #[ct_table(size = 8)]
/// pub struct Regs {
///     pub config: config::Config,
///     pub control: control::Control,
///     #[ct_table(skip)]
///     pub _rsvd: [u8; 2],
/// }
///
/// static REGS: RegsCell = RegsCell::new();
///
/// fn main() {
///     assert_eq!(<RegsCell as RegisterMap>::SIZE, 8);
///     assert_eq!(addr::control::goal::TARGET, 4);
///     REGS.write(addr::control::goal::TARGET, &500u16.to_le_bytes()).unwrap();
///     assert_eq!(Regs::FIELDS.len(), 3);
/// }
/// ```
///
/// # Requirements
///
/// - A struct with named fields and `#[repr(C)]`.
/// - Each field is a type with `#[derive(Section)]`, or is marked
///   `#[ct_table(skip)]`.
/// - No padding, and the struct size equals `size`. Addresses are `u16`, so
///   `size` is at most 65535.
/// - Each section's `base` equals its byte offset in the table.
/// - Each section's module is named after its field and is reachable from
///   the table's module (see `Section`).
/// - At most 255 compare rules and 255 enum and `bool` rules in the whole
///   table.
/// - Do not name the table `T`. The generated impls use `T` as a type
///   parameter.
///
/// # Table attribute `#[ct_table(...)]`
///
/// | Key | Meaning |
/// |-----|---------|
/// | `size = BYTES` | Required. The size of the register map in bytes. It must equal the struct size. |
/// | `hooks = Trait` | Required when a block in the table has hooks. It bounds the hooks type of `dispatch_events`, like the `Section` key. |
///
/// # Field attribute `#[ct_table(skip)]`
///
/// The field is reserved bytes, not a section. The host cannot write it.
///
/// # What it generates
///
/// For a table struct `Regs`:
///
/// - `pub struct RegsCell`, a `#[repr(transparent)]` wrapper around
///   `UnsafeCell<Regs>`. It is `Sync`, so it can go in a `static`. It has:
///   - `const fn new()`.
///   - `unsafe fn table(&self) -> &Regs`. The caller keeps the rules in the
///     crate's "Concurrency and safety" section for as long as the reference
///     lives.
///   - `RegisterMap`, so it has the `RegisterFile` byte methods.
///   - `RegionStorage<Regs>` and `RegionStorageRaw<Regs>`, for typed access.
/// - An impl of `control_table::Region` for `Regs`.
/// - `const FIELDS: [FieldDesc; N]` on `Regs`, the descriptor of every field
///   that is not skipped, with table addresses, in address order.
/// - `const fn new()` on `Regs`.
/// - `fn dispatch_events<H>(&self, abs_addr: u16, len: u16, hooks: &mut H)`
///   on `Regs`. It calls the hook of every hooked field that overlaps
///   `[abs_addr, abs_addr + len)`, with the field's current value. Call it
///   after a write or a commit, for example
///   `REGS.with(|t| t.dispatch_events(addr, len, &mut hooks))`.
/// - `pub mod addr` next to the table, which re-exports each section's
///   `addr` module under the section's field name, like
///   `addr::config::ident::ID`.
/// - Hidden constants (`WRITABLE_WORDS`, the rule arrays) that the
///   `RegisterMap` impl uses.
///
/// # Compile errors
///
/// - The struct has no `#[repr(C)]`, or has `#[repr(packed)]` or another
///   repr.
/// - The type is not a struct with named fields.
/// - `size` is missing, or a key is unknown.
/// - The struct size is not `size`, or the struct has padding.
/// - A section's `base` is not its offset ("section base must equal its byte
///   offset in the table").
/// - A section goes past the end of the table.
/// - More than 255 rules of one kind ("rule index must fit a u8").
#[proc_macro_derive(Table, attributes(ct_table))]
pub fn derive_table(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    table::expand(&input)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}
