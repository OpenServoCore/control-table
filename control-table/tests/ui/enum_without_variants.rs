// An enum with no variant has no starting value for a field.
use control_table::Enum;

#[derive(Copy, Clone, Enum)]
#[repr(u8)]
enum Never {}

fn main() {}
