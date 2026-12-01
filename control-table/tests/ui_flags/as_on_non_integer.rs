// Refuses: `as = Type` on a field that is not an integer.
// Refused by: the Block derive ("`as = Type` needs an integer field").
#![allow(unused)]

#[derive(Copy, Clone)]
pub struct On(bool);

#[repr(C)]
#[derive(control_table::Block)]
pub struct B {
    #[ct_field(as = On)]
    pub on: bool,
}

fn main() {}
