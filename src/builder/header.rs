use std::{fs::File, io::{Read, Write}, path::Path};
use cc6502::{compile::CompilerState, generate::GeneratorState};
use std::io::{Error, ErrorKind};

use crate::builder::consts::write_block_size;

#[repr(u8)]
#[derive(Default, Clone, Copy)]
#[allow(dead_code)]
pub(crate) enum CartRotation {
    #[default]
    None = 0,
    Left = 1,
    Right = 2,
}

#[repr(u8)]
#[derive(Default, Clone, Copy)]
pub(crate) enum CartEeprom {
    #[default]
    None = 0,
    _93C46_16 = 1,
    _93C56_16 = 2,
    _93C66_16 = 3,
    _93C76_16 = 4,
    _93C86_16 = 5,
    _93C46_8 = 0x81,
    _93C56_8 = 0x82,
    _93C66_8 = 0x83,
    _93C76_8 = 0x84,
    _93C86_8 = 0x85,
}

/// Which header to put in front of the generated binary.
#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum HeaderKind {
    /// 64-byte "LYNX" cartridge header (.lnx), for emulators / flash carts.
    #[default]
    Lnx,
    /// 10-byte BLL header (.o), loaded straight into RAM (BLL loader, Handy, ComLynx uploaders).
    Bll,
}

pub(crate) struct CartHeader<'a> {
    pub(crate) bank0_block_size: u16,
    pub(crate) bank1_block_size: u16,
    pub(crate) version: u16,
    pub(crate) name: &'a str,
    pub(crate) author: &'a str,
    pub(crate) rotation: CartRotation,
    pub(crate) aud: u8,
    pub(crate) eeprom: CartEeprom,
    pub(crate) spare: [u8; 3],
}

impl CartHeader<'_> {
    pub(crate) fn to_bytes(&self) -> Vec<u8> {
        let mut data = Vec::with_capacity(64);

        data.extend_from_slice("LYNX".as_bytes());
        data.extend_from_slice(&self.bank0_block_size.to_le_bytes());
        data.extend_from_slice(&self.bank1_block_size.to_le_bytes());
        data.extend_from_slice(&self.version.to_le_bytes());

        let mut buf = [0u8; 32];
        buf[..self.name.len()].copy_from_slice(self.name.as_bytes());
        data.extend_from_slice(&buf);
        let mut buf = [0u8; 16];
        buf[..self.author.len()].copy_from_slice(self.author.as_bytes());
        data.extend_from_slice(&buf);
        data.push(self.rotation as u8);
        data.push(self.aud);
        data.push(self.eeprom as u8);
        data.extend_from_slice(&self.spare);

        data
    }
}

/// BLL executable header:
///
/// | offset | size | content                                   |
/// |--------|------|-------------------------------------------|
/// | 0      | 2    | magic $80 $08                             |
/// | 2      | 2    | load address, big-endian                  |
/// | 4      | 2    | total length incl. this header, big-endian|
/// | 6      | 4    | "BS93"                                    |
pub(crate) struct BllHeader {
    pub(crate) load_address: u16,
}

impl BllHeader {
    pub(crate) const SIZE: usize = 10;
    /// Default load address used by cc65's lynx-bll.cfg.
    pub(crate) const DEFAULT_LOAD_ADDRESS: u16 = 0x0400;

    pub(crate) fn to_bytes(&self, code_len: usize) -> Result<[u8; Self::SIZE], Error> {
        let total = code_len + Self::SIZE;
        let end = self.load_address as usize + code_len;
        if total > u16::MAX as usize || end > 0x10000 {
            return Err(Error::new(
                ErrorKind::InvalidData,
                format!(
                    "BLL image too large: {} bytes loaded at ${:04X} does not fit in 64K",
                    code_len, self.load_address
                ),
            ));
        }
        let addr = self.load_address.to_be_bytes();
        let len = (total as u16).to_be_bytes();
        Ok([0x80, 0x08, addr[0], addr[1], len[0], len[1], b'B', b'S', b'9', b'3'])
    }
}

pub(crate) enum RomHeader<'a> {
    Lnx(CartHeader<'a>),
    Bll(BllHeader),
}

pub(crate) fn create_cart_header(args: &'_ crate::CliArgs) -> CartHeader<'_> {
    CartHeader {
        bank0_block_size: 0,
        bank1_block_size: 0,
        version: args.cart_version,
        name: &args.name,
        author: &args.author,
        rotation: args.rotation.into(),
        aud: args.aud,
        eeprom: args.eeprom.into(),
        spare: [0u8; 3],
    }
}

pub(crate) fn create_bll_header(args: &crate::CliArgs) -> BllHeader {
    BllHeader {
        load_address: args.load_address.unwrap_or(BllHeader::DEFAULT_LOAD_ADDRESS),
    }
}

/// Builds whichever header the command line asked for.
pub(crate) fn create_header(args: &'_ crate::CliArgs) -> RomHeader<'_> {
    match HeaderKind::from(args.header) {
        HeaderKind::Lnx => RomHeader::Lnx(create_cart_header(args)),
        HeaderKind::Bll => RomHeader::Bll(create_bll_header(args)),
    }
}

fn prepend_bytes(rom: &Path, build_header: impl FnOnce(usize) -> Result<Vec<u8>, Error>) -> Result<(), Error> {
    let mut code = Vec::new();
    File::open(rom)?.read_to_end(&mut code)?;

    let mut data = build_header(code.len())?;
    data.extend_from_slice(&code);

    File::create(rom)?.write_all(&data)?;
    Ok(())
}

pub(crate) fn prepend_lnx_header(rom: &Path, header: &CartHeader) -> Result<(), Error> {
    prepend_bytes(rom, |_| Ok(header.to_bytes()))
}

pub(crate) fn prepend_bll_header(rom: &Path, header: &BllHeader) -> Result<(), Error> {
    prepend_bytes(rom, |len| Ok(header.to_bytes(len)?.to_vec()))
}

pub(crate) fn prepend_header(rom: &Path, header: &RomHeader) -> Result<(), Error> {
    match header {
        RomHeader::Lnx(h) => prepend_lnx_header(rom, h),
        RomHeader::Bll(h) => prepend_bll_header(rom, h),
    }
}

pub(crate) fn write_code_header(gstate: &mut GeneratorState, compiler_state: &CompilerState) {
    let _ = write_block_size(gstate, compiler_state);
}
