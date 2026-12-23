//! Framing used by VS Code's `PersistentProtocol`: a 13-byte header followed by the payload.

use std::io::{self, Read, Write};

/// Rejects corrupt lengths before allocating.
const MAX_FRAME: u32 = 1 << 30;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameKind {
    Regular = 1,
    Control = 2,
    Ack = 3,
    Disconnect = 5,
    ReplayRequest = 6,
    Pause = 7,
    Resume = 8,
    KeepAlive = 9,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub kind: FrameKind,
    /// Counts regular frames from 1; zero for other kinds.
    pub id: u32,
    /// The highest regular frame id received from the other side.
    pub ack: u32,
    pub data: Vec<u8>,
}

impl Frame {
    pub fn write(&self, out: &mut impl Write) -> io::Result<()> {
        let mut header = [0; 13];
        header[0] = self.kind as u8;
        header[1..5].copy_from_slice(&self.id.to_be_bytes());
        header[5..9].copy_from_slice(&self.ack.to_be_bytes());
        header[9..13].copy_from_slice(&(self.data.len() as u32).to_be_bytes());
        out.write_all(&header)?;
        out.write_all(&self.data)
    }

    pub fn read(input: &mut impl Read) -> io::Result<Frame> {
        let mut header = [0; 13];
        input.read_exact(&mut header)?;
        let word = |at: usize| u32::from_be_bytes(header[at..at + 4].try_into().unwrap());
        let kind = match header[0] {
            1 => FrameKind::Regular,
            2 => FrameKind::Control,
            3 => FrameKind::Ack,
            5 => FrameKind::Disconnect,
            6 => FrameKind::ReplayRequest,
            7 => FrameKind::Pause,
            8 => FrameKind::Resume,
            9 => FrameKind::KeepAlive,
            other => return Err(invalid(format!("unknown frame type {other}"))),
        };
        let len = word(9);
        if len > MAX_FRAME {
            return Err(invalid(format!("frame of {len} bytes")));
        }
        let mut data = vec![0; len as usize];
        input.read_exact(&mut data)?;
        Ok(Frame { kind, id: word(1), ack: word(5), data })
    }
}

pub fn invalid(message: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}
