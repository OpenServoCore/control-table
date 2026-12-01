// Hole (new surface): a hand-made token types any byte as a `bool` or an enum.
// Refused by: only the derives make a `Field`; its constructor is `unsafe` (E0133).
#![allow(unused)]
use control_table::Field;

include!("support/table.rs");

fn main() {
    let forged: Field<config::Config, Mode> = Field::new(0);
    let _ = REGS.get(forged);
}
