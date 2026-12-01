//! Derive macros for the [control-table](https://github.com/OpenServoCore/control-table) crate.
//!
//! This crate is not meant to be a direct dependency. `control-table`
//! re-exports the macros (`Block`, `Enum`, `Section`, `Table`, and `Flags` with
//! its `bitflags` feature), and the code they generate refers to
//! `::control_table`. The crate-level docs of `control-table` explain the model
//! and how the pieces fit together. The docs here are the reference for each
//! macro's attributes and errors.

use proc_macro::TokenStream;
use syn::{DeriveInput, parse_macro_input};

mod block;
mod common;
mod enums;
mod flags;
mod section;
mod table;

#[doc = include_str!("../docs/block.md")]
#[proc_macro_derive(Block, attributes(ct_field, ct_block))]
pub fn derive_block(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    block::expand(&input)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

#[doc = include_str!("../docs/enum.md")]
#[proc_macro_derive(Enum)]
pub fn derive_enum(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    enums::expand(&input)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

#[doc = include_str!("../docs/section.md")]
#[proc_macro_derive(Section, attributes(ct_section))]
pub fn derive_section(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    section::expand(&input)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

#[doc = include_str!("../docs/table.md")]
#[proc_macro_derive(Table, attributes(ct_table))]
pub fn derive_table(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    table::expand(&input)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

#[doc = include_str!("../docs/flags.md")]
#[proc_macro_derive(Flags)]
pub fn derive_flags(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    flags::expand(&input)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}
