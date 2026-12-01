// Guards: a field token of one table cannot be used on another table's cell.
// Refused by: `get` wants `Section: SectionOf<Table>` (E0277).
#![allow(unused)]

include!("support/table.rs");

fn main() {
    let _ = other::OTHER.get(field::config::limits::MODE);
}
