// An array whose length names a constant: the constant is in scope where the
// block is, and the field tokens are generated in the section's module.
use control_table::{Block, RegisterFile, Table};

pub const SAMPLES: usize = 3;

#[repr(C)]
#[derive(Block)]
pub struct Page {
    pub samples: [u16; SAMPLES],
    pub count: u16,
}

mod data {
    use super::Page;
    use control_table::Section;

    #[repr(C)]
    #[derive(Section)]
    #[ct_section(base = 0x0000, size = 8)]
    pub struct Data {
        pub page: Page,
    }
}

#[repr(C)]
#[derive(Table)]
#[ct_table(size = 8)]
pub struct Regs {
    pub data: data::Data,
}

#[test]
fn an_array_sized_by_a_constant_has_element_tokens() {
    let cell = RegsCell::new();
    for (i, f) in field::data::page::SAMPLES.elems().enumerate() {
        cell.set(f, 100 + i as u16);
    }
    cell.set(field::data::page::COUNT, 3);
    let mut got = [0u8; 8];
    cell.read(0, &mut got).unwrap();
    assert_eq!(got, [100, 0, 101, 0, 102, 0, 3, 0]);
    let last = field::data::page::SAMPLES.at(2).unwrap();
    assert_eq!(cell.get(last), 102);
    assert!(field::data::page::SAMPLES.at(3).is_none());
}
