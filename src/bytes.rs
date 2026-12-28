//! Reading big-endian numbers.

use crate::{Error, Result};

/// What is left of some data.
#[derive(Clone, Copy)]
pub(crate) struct Bytes<'a>(pub &'a [u8]);

impl<'a> Bytes<'a> {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn take(&mut self, count: usize) -> Result<&'a [u8]> {
        let (taken, rest) = self
            .0
            .split_at_checked(count)
            .ok_or(Error::Damaged("the data ends too early"))?;
        self.0 = rest;
        Ok(taken)
    }

    pub fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        let mut array = [0; N];
        array.copy_from_slice(self.take(N)?);
        Ok(array)
    }

    pub fn u8(&mut self) -> Result<u8> {
        self.array().map(u8::from_be_bytes)
    }

    pub fn u16(&mut self) -> Result<u16> {
        self.array().map(u16::from_be_bytes)
    }

    pub fn i16(&mut self) -> Result<i16> {
        self.array().map(i16::from_be_bytes)
    }

    pub fn u24(&mut self) -> Result<u32> {
        let [a, b, c] = self.array()?;
        Ok(u32::from_be_bytes([0, a, b, c]))
    }

    pub fn u32(&mut self) -> Result<u32> {
        self.array().map(u32::from_be_bytes)
    }

    /// Takes a box of an MP4 file: its type and contents. `None` at the end, or
    /// when what follows is not a box.
    pub fn mp4_box(&mut self) -> Option<([u8; 4], Bytes<'a>)> {
        let mut rest = *self;
        let size = rest.u32().ok()? as usize;
        let kind = rest.array().ok()?;
        let contents = match size {
            0 => rest.take(rest.0.len()),
            _ => rest.take(size.checked_sub(8)?),
        };
        let contents = contents.ok()?;
        *self = rest;
        Some((kind, Bytes(contents)))
    }
}
