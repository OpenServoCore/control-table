//! Where a block may live. A section finds its blocks through their types,
//! so a block can be in another module, come after its section in the file,
//! share its name with a block elsewhere, and be named by a path.

use control_table::{RegisterFile, Table};

// The section comes first in the file. Its block is defined further down.
mod first {
    use super::early::Limits;
    use control_table::Section;

    #[repr(C)]
    #[derive(Section)]
    #[ct_section(base = 0, size = 2)]
    pub struct First {
        pub limits: Limits,
    }
}

// The block type is named by a path, with no `use`.
mod second {
    use control_table::Section;

    #[repr(C)]
    #[derive(Section)]
    #[ct_section(base = 2, size = 2)]
    pub struct Second {
        pub limits: crate::late::Limits,
    }
}

// Two blocks with the same name, in sibling modules.
mod early {
    use control_table::Block;

    #[repr(C)]
    #[derive(Block)]
    pub struct Limits {
        pub x: u8,
        pub y: bool,
    }
}

mod late {
    use control_table::Block;

    #[repr(C)]
    #[derive(Block)]
    pub struct Limits {
        #[ct_field(le = 500u16)]
        pub p: u16,
    }
}

#[repr(C)]
#[derive(Table)]
#[ct_table(size = 4)]
pub struct Regs {
    pub first: first::First,
    pub second: second::Second,
}

#[test]
fn each_section_reads_the_fields_of_its_own_block() {
    assert_eq!(addr::first::limits::X, 0);
    assert_eq!(addr::first::limits::Y, 1);
    assert_eq!(addr::second::limits::P, 2);

    let regs = RegsCell::new();
    regs.write(addr::second::limits::P, &[1, 1]).unwrap();
    assert_eq!(regs.get(field::second::limits::P), 0x0101);
    assert!(regs.write(addr::second::limits::P, &[0xFF, 0xFF]).is_err());
    assert!(regs.write(addr::first::limits::Y, &[2]).is_err());
    regs.set(field::first::limits::Y, true);
    assert!(regs.get(field::first::limits::Y));
}
