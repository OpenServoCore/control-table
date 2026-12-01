# control-table-derive

These are the derive macros (`Block`, `Enum`, `Section`, `Table` and `Flags`) for the [control-table](https://github.com/OpenServoCore/control-table) crate.

This crate is not meant to be added to a `Cargo.toml` on its own. A project depends on `control-table`, which re-exports the macros. The code the macros generate refers to `::control_table`, so it does not compile without it.

The docs of each macro list its attributes, what it generates and the compile errors it raises.

## License

Licensed under either of [Apache License, Version 2.0](https://github.com/OpenServoCore/control-table/blob/main/LICENSE-APACHE) or [MIT license](https://github.com/OpenServoCore/control-table/blob/main/LICENSE-MIT) at your option.
