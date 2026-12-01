// Flag sets and packed bit fields as table fields: a `bitflags` type with
// `#[derive(Flags)]`, and an integer field that `get` and `set` treat as a
// `bitfield-struct` type through `as`.
//
// cargo run --example flags --features bitflags

use bitfield_struct::bitfield;
use bitflags::bitflags;
use control_table::{Block, Error, FieldKind, Flags, RegisterFile, Table, ValidationKind};

/// The faults the firmware can stop on.
#[derive(Copy, Clone, PartialEq, Eq, Debug, Flags)]
pub struct Fault(u8);

bitflags! {
    impl Fault: u8 {
        const OVER_CURRENT = 1 << 0;
        const OVER_TEMP = 1 << 1;
        const STALL = 1 << 2;
    }
}

/// Two 8-bit gains packed in one 16-bit register.
#[bitfield(u16)]
pub struct Gains {
    pub p: u8,
    pub d: u8,
}

#[repr(C)]
#[derive(Block)]
pub struct Status {
    // The faults the firmware has seen. The host can only read them.
    #[ct_field(access = ro)]
    pub fault: Fault,
    // The faults the host wants the firmware to stop on.
    pub fault_mask: Fault,
    #[ct_field(as = Gains)]
    pub gains: u16,
}

mod status {
    use super::Status;
    use control_table::Section;

    #[repr(C)]
    #[derive(Section)]
    #[ct_section(base = 0x0000, size = 4)]
    pub struct StatusSection {
        pub status: Status,
    }
}

#[repr(C)]
#[derive(Table)]
#[ct_table(size = 4)]
pub struct Regs {
    pub status: status::StatusSection,
}

fn main() {
    use addr::status::status as a;
    use field::status::status as f;

    let regs = RegsCell::new();

    // The host turns on two faults. Bit 3 is not a fault, so a write with it
    // is refused and the mask stays as it was.
    regs.write(a::FAULT_MASK, &[0b0000_0011]).unwrap();
    let unknown_bit = regs.write(a::FAULT_MASK, &[0b0000_1000]);
    assert_eq!(
        unknown_bit,
        Err(Error::ValidationError(ValidationKind::Compare))
    );

    // The firmware reads the mask as a `Fault` and records what it saw.
    let mask = regs.get(f::FAULT_MASK);
    assert_eq!(mask, Fault::OVER_CURRENT | Fault::OVER_TEMP);
    let seen = Fault::OVER_TEMP | Fault::STALL;
    regs.set(f::FAULT, seen);

    // A host tool reads the byte and names its bits from the descriptor.
    let mut byte = [0u8];
    regs.read(a::FAULT, &mut byte).unwrap();
    let desc = Regs::FIELDS.iter().find(|d| d.name == "fault").unwrap();
    let FieldKind::Flags(flags) = desc.kind else {
        unreachable!("`fault` is a flags field");
    };
    let names: Vec<&str> = flags
        .iter()
        .filter(|flag| u32::from(byte[0]) & flag.mask == flag.mask)
        .map(|flag| flag.name)
        .collect();
    assert_eq!(names, ["OVER_TEMP", "STALL"]);

    // The gains field holds a `u16`, and `get` and `set` take `Gains`.
    regs.set(f::GAINS, Gains::new().with_p(12).with_d(3));
    let mut bytes = [0u8; 2];
    regs.read(a::GAINS, &mut bytes).unwrap();
    assert_eq!(bytes, [12, 3]);
    let gains = regs.get(f::GAINS);
    assert_eq!((gains.p(), gains.d()), (12, 3));

    println!(
        "fault = {}, p = {}, d = {}",
        names.join(" | "),
        gains.p(),
        gains.d()
    );
}
