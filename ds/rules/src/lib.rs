// SPDX-License-Identifier: GPL-2.0-or-later
// SPDX-FileCopyrightText: Copyright fincs, devkitPro
//! What the DS program accepts from the computer: the header of the program and where its parts
//! may go. Nothing here touches the hardware.

#![no_std]

use core::ops::Range;

/// The part of a header that is in both kinds of programs.
pub const NDS_HEADER_SIZE: usize = 0x160;
pub const DSI_HEADER_SIZE: usize = 0x1000;

/// The DS program asks for the DSi header and the DSi parts with this bit of its response.
pub const RESPONSE_DSI: u32 = 1 << 16;

pub const ARM9_MAIN: Range<u32> = 0x0200_0000..0x0230_0000;
pub const ARM7_MAIN: Range<u32> = 0x0238_0000..0x023C_0000;
pub const ARM7_WRAM: Range<u32> = 0x037F_8000..0x0380_F000;
pub const ARM9I_MAIN: Range<u32> = 0x0240_0000..0x0268_0000;
pub const ARM7I_MAIN: Range<u32> = 0x02E8_0000..0x02F8_8000;

/// A binary and where it runs.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Section {
    pub address: u32,
    pub size: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Fault {
    Address,
    Size,
}

impl Section {
    fn read(header: &[u8], address: usize, size: usize) -> Self {
        let word = |at: usize| {
            u32::from_le_bytes([header[at], header[at + 1], header[at + 2], header[at + 3]])
        };
        Self {
            address: word(address),
            size: word(size),
        }
    }

    fn check(self, areas: &[Range<u32>]) -> Result<(), Fault> {
        let area = areas.iter().find(|area| area.contains(&self.address));
        match area {
            None => Err(Fault::Address),
            Some(area) if self.size > area.end - self.address => Err(Fault::Size),
            Some(_) => Ok(()),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Program {
    pub unitcode: u8,
    pub arm9: Section,
    pub arm7: Section,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mismatch {
    /// The console is a DSi in DSi mode and the program only knows the DS.
    NoDsiSupport,
    /// The program only runs on a DSi.
    DsiOnly,
}

impl Program {
    pub fn parse(header: &[u8; NDS_HEADER_SIZE]) -> Self {
        Self {
            unitcode: header[0x12],
            arm9: Section::read(header, 0x28, 0x2C),
            arm7: Section::read(header, 0x38, 0x3C),
        }
    }

    /// Whether the program runs in the mode of the console.
    pub fn check_mode(&self, dsi: bool) -> Result<(), Mismatch> {
        let supports_dsi = self.unitcode & 2 != 0;
        if dsi && !supports_dsi {
            Err(Mismatch::NoDsiSupport)
        } else if !dsi && supports_dsi && self.unitcode & 1 != 0 {
            Err(Mismatch::DsiOnly)
        } else {
            Ok(())
        }
    }

    pub fn check_arm9(&self) -> Result<(), Fault> {
        self.arm9.check(&[ARM9_MAIN])
    }

    pub fn check_arm7(&self) -> Result<(), Fault> {
        self.arm7.check(&[ARM7_MAIN, ARM7_WRAM])
    }

    /// Where the ARM7 binary waits. The WRAM is in use until the new program starts.
    pub fn arm7_load_address(&self) -> u32 {
        if self.arm7.address >= ARM7_WRAM.start {
            ARM7_MAIN.start
        } else {
            self.arm7.address
        }
    }

    /// The command line goes right after the ARM9 binary. Returns its address and the room there.
    pub fn command_line(&self) -> Section {
        let address = self.arm9.address.wrapping_add(self.arm9.size);
        Section {
            address,
            size: ARM9_MAIN.end.saturating_sub(address),
        }
    }
}

/// The two DSi binaries of a DSi header, checked.
pub fn dsi_sections(header: &[u8; DSI_HEADER_SIZE]) -> Result<(Section, Section), (&str, Fault)> {
    let arm9 = Section::read(header, 0x1C8, 0x1CC);
    let arm7 = Section::read(header, 0x1D8, 0x1DC);
    arm9.check(&[ARM9I_MAIN]).map_err(|f| ("arm9i", f))?;
    arm7.check(&[ARM7I_MAIN]).map_err(|f| ("arm7i", f))?;
    Ok((arm9, arm7))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn program(unitcode: u8, arm9: (u32, u32), arm7: (u32, u32)) -> Program {
        let mut header = [0; NDS_HEADER_SIZE];
        header[0x12] = unitcode;
        for (at, value) in [
            (0x28, arm9.0),
            (0x2C, arm9.1),
            (0x38, arm7.0),
            (0x3C, arm7.1),
        ] {
            header[at..at + 4].copy_from_slice(&value.to_le_bytes());
        }
        Program::parse(&header)
    }

    #[test]
    fn areas() {
        let good = program(0, (0x0200_0000, 0x30_0000), (0x037F_8000, 0x1_7000));
        assert_eq!(good.check_arm9(), Ok(()));
        assert_eq!(good.check_arm7(), Ok(()));
        assert_eq!(good.arm7_load_address(), 0x0238_0000);
        assert_eq!(
            good.command_line(),
            Section {
                address: 0x0230_0000,
                size: 0
            }
        );

        let bad = program(0, (0x0200_0000, 0x30_0001), (0x023C_0000, 0));
        assert_eq!(bad.check_arm9(), Err(Fault::Size));
        assert_eq!(bad.check_arm7(), Err(Fault::Address));
        let huge = program(0, (0x022F_FFFF, u32::MAX), (0x0238_0000, 4));
        assert_eq!(huge.check_arm9(), Err(Fault::Size));
        assert_eq!(huge.arm7_load_address(), 0x0238_0000);
    }

    #[test]
    fn modes() {
        let mode = |unitcode, dsi| program(unitcode, (0, 0), (0, 0)).check_mode(dsi);
        assert_eq!(mode(0, false), Ok(()));
        assert_eq!(mode(0, true), Err(Mismatch::NoDsiSupport));
        assert_eq!(mode(2, false), Ok(()));
        assert_eq!(mode(2, true), Ok(()));
        assert_eq!(mode(3, false), Err(Mismatch::DsiOnly));
    }

    #[test]
    fn dsi_header() {
        let mut header = [0; DSI_HEADER_SIZE];
        assert_eq!(dsi_sections(&header), Err(("arm9i", Fault::Address)));
        header[0x1C8..0x1CC].copy_from_slice(&ARM9I_MAIN.start.to_le_bytes());
        header[0x1D8..0x1DC].copy_from_slice(&ARM7I_MAIN.start.to_le_bytes());
        header[0x1DC..0x1E0].copy_from_slice(&0x10_8001u32.to_le_bytes());
        assert_eq!(dsi_sections(&header), Err(("arm7i", Fault::Size)));
    }
}
