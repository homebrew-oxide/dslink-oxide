// SPDX-License-Identifier: GPL-2.0-or-later

//! The computer side of dslink: find a waiting DS and send it a program.

use std::fmt;
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::ops::Range;
use std::time::{Duration, Instant};

/// The UDP and TCP port of the DS program.
pub const PORT: u16 = 17491;

/// The command line buffer of upstream, which bounds the arguments of the program.
const COMMAND_LINE_LIMIT: usize = 3072;

const DSI_HEADER: u32 = 1 << 16;

/// Asks who is waiting and returns the address of the first answer.
pub fn discover(target: Ipv4Addr, listen: u16) -> io::Result<Option<Ipv4Addr>> {
    let send = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
    send.set_broadcast(true)?;
    let receive = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, listen))?;
    let mut answer = [0; 256];
    for _ in 0..10 {
        if let Err(error) = send.send_to(b"dsboot", (target, PORT)) {
            eprintln!("sendto: {error}");
        }
        let until = Instant::now() + Duration::from_millis(150);
        loop {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            receive.set_read_timeout(Some(left))?;
            match receive.recv_from(&mut answer) {
                Ok((length, SocketAddr::V4(from))) if answer[..length].starts_with(b"bootds") => {
                    return Ok(Some(*from.ip()));
                }
                Ok(_) => {}
                Err(_) => break,
            }
        }
    }
    Ok(None)
}

/// An address as `inet_addr` of C reads it: one to four parts in decimal, octal or hex.
pub fn parse_address(text: &str) -> Option<Ipv4Addr> {
    let parts = text
        .split('.')
        .map(|part| {
            let (digits, radix) = match part.as_bytes() {
                [b'0', b'x' | b'X', ..] => (&part[2..], 16),
                [b'0', _, ..] => (&part[1..], 8),
                _ => (part, 10),
            };
            let digits_only = digits.bytes().all(|b| b.is_ascii_alphanumeric());
            digits_only.then(|| u32::from_str_radix(digits, radix).ok())?
        })
        .collect::<Option<Vec<u32>>>()?;
    let (&last, front) = parts.split_last()?;
    if front.len() > 3 || front.iter().any(|&part| part > 0xFF) {
        return None;
    }
    // The last part fills all bytes that the others leave.
    if u64::from(last) >= 1 << (32 - 8 * front.len()) {
        return None;
    }
    let address = (0..)
        .zip(front)
        .fold(last, |sum, (at, &part)| sum | part << (24 - 8 * at));
    Some(address.into())
}

/// The arguments of the program, prefixed by their length. The first one is the file itself.
pub fn command_line(file: &[u8], arguments: &[&[u8]]) -> Option<Vec<u8>> {
    let mut line = vec![0; 4];
    line.extend_from_slice(b"dslink:/");
    line.extend_from_slice(file);
    line.push(0);
    if line.len() > COMMAND_LINE_LIMIT - 2 {
        return None;
    }
    for argument in arguments {
        // Upstream drops the arguments that do not fit, and all that follow them.
        if line.len() + argument.len() + 1 >= COMMAND_LINE_LIMIT - 2 {
            break;
        }
        line.extend_from_slice(argument);
        line.push(0);
    }
    let length = (line.len() - 4) as u32;
    line[..4].copy_from_slice(&length.to_le_bytes());
    Some(line)
}

#[derive(Debug)]
pub enum Error {
    /// The file is shorter than a part that its header names.
    Truncated,
    InvalidResponse,
    /// The DS does not take the program. The code is 1 for the ARM9 and 2 for the ARM7 part.
    Refused(u32),
    Send(&'static str, io::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Truncated => f.write_str("The file is shorter than its header says"),
            Self::InvalidResponse => f.write_str("Invalid response"),
            Self::Refused(1) => f.write_str("Invalid ARM9 address/length"),
            Self::Refused(2) => f.write_str("Invalid ARM7 address/length"),
            Self::Refused(code) => write!(f, "The DS refused the program with code {code}"),
            Self::Send(what, error) => write!(f, "Failed sending {what}: {error}"),
        }
    }
}

impl std::error::Error for Error {}

/// The part of the file whose offset and size the header holds at these positions.
fn part(file: &[u8], offset: usize, size: usize) -> Result<Range<usize>, Error> {
    let word = |at: usize| {
        let bytes = file.get(at..at + 4).ok_or(Error::Truncated)?;
        let bytes = bytes.try_into().expect("four bytes");
        Ok::<_, Error>(u32::from_le_bytes(bytes) as usize)
    };
    let (start, length) = (word(offset)?, word(size)?);
    let end = start.checked_add(length).ok_or(Error::Truncated)?;
    if length > 0 && end > file.len() {
        return Err(Error::Truncated);
    }
    Ok(if length == 0 { 0..0 } else { start..end })
}

fn write(link: &mut impl Write, what: &'static str, data: &[u8]) -> Result<(), Error> {
    link.write_all(data).map_err(|e| Error::Send(what, e))
}

/// Sends a `.nds` file over an open connection. `progress` gets a line for every step.
pub fn send(
    mut link: impl Read + Write,
    file: &[u8],
    command_line: &[u8],
    mut progress: impl FnMut(&str),
) -> Result<(), Error> {
    let header = file.get(..0x200).ok_or(Error::Truncated)?;

    progress("Sending NDS header ...");
    write(&mut link, "header", header)?;
    let mut response = [0; 4];
    link.read_exact(&mut response)
        .map_err(|_| Error::InvalidResponse)?;
    let response = u32::from_le_bytes(response);
    if response & 0xF != 0 {
        return Err(Error::Refused(response & 0xF));
    }

    let dsi = response & DSI_HEADER != 0;
    if dsi {
        progress("Sending DSi header ...");
        write(
            &mut link,
            "header",
            file.get(..0x1000).ok_or(Error::Truncated)?,
        )?;
    }

    let arm7 = &file[part(file, 0x30, 0x3C)?];
    let arm9 = &file[part(file, 0x20, 0x2C)?];
    progress(&format!("Sending arm7, {} bytes", arm7.len()));
    write(&mut link, "arm7 binary", arm7)?;
    progress(&format!("Sending arm9, {} bytes", arm9.len()));
    write(&mut link, "arm9 binary", arm9)?;

    if dsi {
        for (name, what, offset, size) in [
            ("arm7i", "arm7i binary", 0x1D0, 0x1DC),
            ("arm9i", "arm9i binary", 0x1C0, 0x1CC),
        ] {
            let data = &file[part(file, offset, size)?];
            if !data.is_empty() {
                progress(&format!("Sending {name}, {} bytes", data.len()));
                write(&mut link, what, data)?;
            }
        }
    }
    write(&mut link, "command line", command_line)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Link {
        response: io::Cursor<[u8; 4]>,
        sent: Vec<u8>,
    }

    impl Read for Link {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            self.response.read(buffer)
        }
    }

    impl Write for Link {
        fn write(&mut self, data: &[u8]) -> io::Result<usize> {
            self.sent.extend_from_slice(data);
            Ok(data.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn link(response: u32) -> Link {
        Link {
            response: io::Cursor::new(response.to_le_bytes()),
            sent: Vec::new(),
        }
    }

    fn program() -> Vec<u8> {
        let mut file = vec![0; 0x1800];
        let mut set =
            |at: usize, value: u32| file[at..at + 4].copy_from_slice(&value.to_le_bytes());
        set(0x20, 0x1000);
        set(0x2C, 3);
        set(0x30, 0x1100);
        set(0x3C, 2);
        set(0x1C0, 0x1200);
        set(0x1CC, 1);
        file[0x1000..0x1003].copy_from_slice(b"999");
        file[0x1100..0x1102].copy_from_slice(b"77");
        file[0x1200] = b'i';
        file
    }

    #[test]
    fn order_of_the_parts() {
        let file = program();
        let mut ds = link(0);
        send(&mut ds, &file, b"line", |_| {}).unwrap();
        assert_eq!(ds.sent, [&file[..0x200], b"77999line"].concat());

        let mut dsi = link(DSI_HEADER);
        send(&mut dsi, &file, b"line", |_| {}).unwrap();
        assert_eq!(
            dsi.sent,
            [&file[..0x200], &file[..0x1000], b"77999iline"].concat()
        );
    }

    #[test]
    fn failures() {
        let mut ds = link(2);
        let error = send(&mut ds, &program(), b"", |_| {}).unwrap_err();
        assert!(matches!(error, Error::Refused(2)));
        assert_eq!(ds.sent.len(), 0x200);
        assert!(matches!(
            send(link(0), &[0; 10], b"", |_| {}),
            Err(Error::Truncated)
        ));
        let mut file = program();
        file[0x2C..0x30].fill(0xFF);
        assert!(matches!(
            send(link(0), &file, b"", |_| {}),
            Err(Error::Truncated)
        ));
    }

    #[test]
    fn command_lines() {
        let line = command_line(b"a.nds", &[b"-x", b"y"]).unwrap();
        assert_eq!(line, *b"\x13\0\0\0dslink:/a.nds\0-x\0y\0");
        let long = [b'a'; 3060];
        let line = command_line(b"f", &[&long, b"z"]).unwrap();
        assert_eq!(line.len(), 4 + 10);
        assert!(command_line(&long, &[]).is_none());
    }

    #[test]
    fn addresses() {
        let parsed = |text| parse_address(text).map(|a| a.octets());
        assert_eq!(parsed("192.168.0.12"), Some([192, 168, 0, 12]));
        assert_eq!(parsed("127.1"), Some([127, 0, 0, 1]));
        assert_eq!(parsed("0x7f.0.0.010"), Some([127, 0, 0, 8]));
        assert_eq!(parsed("1.2.65535"), Some([1, 2, 255, 255]));
        assert_eq!(parsed("256.1.1.1"), None);
        assert_eq!(parsed("ds.local"), None);
        assert_eq!(parsed("+1.2.3.4"), None);
        assert_eq!(parsed(""), None);
    }
}
