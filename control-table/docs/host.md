# Descriptors for a host tool

`Regs::FIELDS` is a `const` list of [`FieldDesc`], one per field that is not skipped, in address order. It has each field's name, table address, width, whether the host can write it, its [`FieldKind`] (with the variant names of an enum or the flag names of a `Flags` type) and the `min` and `max` from its compare rules. An array field has the kind of one element and the number of elements in `count`. A host tool can walk the list to print a register list or generate a client. The same list is [`RegisterMap::FIELDS`] on the cell type, for code that is generic over tables.

A `const` is only placed in the binary where code uses it. If the firmware never reads `FIELDS`, the descriptors take no flash.

# The host side

The `host` feature adds the `host` module. It writes a table's descriptors to a JSON file and reads that file back in a host tool. It needs `std` and brings in `serde` and `serde_json`, so leave it off in the firmware build.

The export is a few lines in the crate that defines the table:

```rust,no_run
# #[cfg(feature = "host")]
# mod example {
# use control_table::{Block, Table};
# #[repr(C)]
# #[derive(Block)]
# pub struct Limits {
#     pub max_ratio: u8,
# }
# mod config {
#     use super::Limits;
#     use control_table::Section;
#     #[repr(C)]
#     #[derive(Section)]
#     #[ct_section(base = 0, size = 1)]
#     pub struct Config {
#         pub limits: Limits,
#     }
# }
# #[repr(C)]
# #[derive(Table)]
# #[ct_table(size = 1)]
# pub struct Regs {
#     pub config: config::Config,
# }
use control_table::host::{self, Descriptor};

# pub fn main() -> Result<(), Box<dyn std::error::Error>> {
let json = host::to_json(&Descriptor::of::<RegsCell>())?;
std::fs::write("regs.json", json)?;
# Ok(())
# }
# }
# fn main() {
#     #[cfg(feature = "host")]
#     example::main().unwrap();
# }
```

They can go in an example, a small `bin` target or a test. The crate has no command line tool for this, because the field list is a constant of the table type and the program that reads it has to be built together with the table. The `export` example in the repository is a full program.

When the JSON file is checked in, a test can make sure it stays in step with the table. `host::check_file` compares the file with a fresh export and fails with the first line that differs:

```rust,no_run
# #[cfg(feature = "host")]
# mod example {
# use control_table::{Block, Table};
# #[repr(C)]
# #[derive(Block)]
# pub struct Limits {
#     pub max_ratio: u8,
# }
# mod config {
#     use super::Limits;
#     use control_table::Section;
#     #[repr(C)]
#     #[derive(Section)]
#     #[ct_section(base = 0, size = 1)]
#     pub struct Config {
#         pub limits: Limits,
#     }
# }
# #[repr(C)]
# #[derive(Table)]
# #[ct_table(size = 1)]
# pub struct Regs {
#     pub config: config::Config,
# }
use control_table::host::{self, Descriptor};

#[test]
fn regs_json_is_fresh() {
    let json = host::to_json(&Descriptor::of::<RegsCell>()).unwrap();
    host::check_file("regs.json", &json).unwrap();
}
# }
# fn main() {}
```

The descriptor types derive `Serialize` and `Deserialize`, so they work with any serde format and not only JSON. The file can also carry extra keys, like a model name or a firmware version. To add them, make a struct with those keys and with `table_size` and `fields` from the `host::Descriptor`, derive `Serialize` on it (with `serde` added to the project's `Cargo.toml`) and pass it to `host::to_json`. The reader skips keys it does not know, so that file still parses as a plain descriptor.

In the host tool, `host::Descriptor::parse` reads the file and `field` finds a field by name. Then `host::decode` turns the bytes read from the device into a `host::Value`, and `host::encode` turns a value into the bytes to write. Both follow the field's kind. A `Flags` field is read and written as an unsigned integer, and the descriptor has the flag names. An array field is a `host::Value::Array` with one value per element.
