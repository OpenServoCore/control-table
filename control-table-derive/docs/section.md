Derives a section from a `#[repr(C)]` struct of blocks.

```rust
use control_table::{Block, Table};

#[repr(C)]
#[derive(Block)]
pub struct Ident {
    #[ct_field(access = ro)]
    pub model: u16,
    pub id: u8,
    pub spare: u8,
}

// The module is named after the table field that holds the section.
mod config {
    use super::Ident;
    use control_table::Section;

    #[repr(C)]
    #[derive(Section)]
    #[ct_section(base = 0x0000, size = 16)]
    pub struct Config {
        pub ident: Ident,
        // Room to grow, not writable.
        #[ct_section(skip)]
        pub _rsvd: [u8; 12],
    }
}

#[repr(C)]
#[derive(Table)]
#[ct_table(size = 16)]
pub struct Regs {
    pub config: config::Config,
}

fn main() {
    assert_eq!(config::Config::BASE, 0);
    assert_eq!(config::Config::SIZE, 16);
    assert_eq!(config::addr::ident::ID, 2);
    assert_eq!(addr::config::ident::ID, 2);
    assert_eq!(field::config::ident::ID.addr(), 2);
}
```

# Requirements

- A struct with named fields and `#[repr(C)]`.
- Each field is a type with `#[derive(Block)]`, written as a plain path like `Ident` or `blocks::Ident`, or is marked `#[ct_section(skip)]`.
- No padding, and the struct size equals `size`.
- The section is in its own module, named after the table field that holds it and reachable from the table's module. The derive puts an `addr` and a `field` module next to the struct, and the `Table` derive re-exports them from there.
- Each block is in the same crate as the section, in any module and in any order.

# Section attribute `#[ct_section(...)]`

| Key | Meaning |
|-----|---------|
| `base = ADDR` | Required. The address of the section's first byte. The `Table` derive checks that it equals the section's offset in the table. |
| `size = BYTES` | Required. The size of the section in bytes. It must equal the struct size. |

# Field attribute `#[ct_section(skip)]`

The field is reserved bytes, not a block. It gets no addresses and the host cannot write it. Use it to fill the section up to `size`. Its type is an integer or an array of integers, like `[u8; 12]`.

# What it generates

- `const BASE: u16` and `const SIZE: u16`, from the attribute.
- `const fn new()`, which calls `new()` on each block.
- `pub mod addr` next to the struct, with one module per block field. Each holds a `u16` constant per field of the block, like `config::addr::ident::ID`. The values are table addresses.
- `pub mod field` next to the struct, laid out the same way, with one `control_table::Field` token per field, like `config::field::ident::ID`. A token works on the cell of every table that holds this section.
- Hidden items that the `Table` derive reads, impls of hidden traits for the layout and the hooks.

# Compile errors

- The struct has no `#[repr(C)]`, or has `#[repr(packed)]` or another repr.
- The type is not a struct with named fields.
- `base` or `size` is missing, or a key is unknown.
- The struct size is not `size` ("Section struct size does not equal its `size`").
- The struct has padding.
- A field type is not a plain path, or is not a `Block` (E0277, "`Plain` is not a block").
