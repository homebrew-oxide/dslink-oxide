// SPDX-License-Identifier: GPL-2.0-or-later

use std::ffi::OsString;
use std::fs;
use std::net::{Ipv4Addr, TcpStream};
use std::process::ExitCode;

struct Arguments {
    address: Option<String>,
    /// The program and its own arguments.
    rest: Vec<OsString>,
}

/// Options end at the first other argument, the rest belongs to the program on the DS.
fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Arguments, String> {
    let mut address = None;
    let mut rest = Vec::new();
    while let Some(arg) = args.next() {
        match arg.as_encoded_bytes() {
            b"--" => break,
            [b'-', b'a', attached @ ..] => {
                address = Some(if attached.is_empty() {
                    let value = args.next().ok_or("Option -a requires an argument.")?;
                    value.to_string_lossy().into_owned()
                } else {
                    String::from_utf8_lossy(attached).into_owned()
                });
            }
            [b'-', letter, ..] => {
                return Err(format!("Unknown option `-{}'.", letter.escape_ascii()));
            }
            _ => {
                rest.push(arg);
                break;
            }
        }
    }
    rest.extend(args);
    Ok(Arguments { address, rest })
}

fn run(address: Option<&str>, file: &OsString, arguments: &[OsString]) -> Result<(), String> {
    let arguments: Vec<&[u8]> = arguments.iter().map(|a| a.as_encoded_bytes()).collect();
    let line = dslink::command_line(file.as_encoded_bytes(), &arguments)
        .ok_or("The file name is too long")?;

    let address = match address {
        Some(text) => dslink::parse_address(text).filter(|&a| a != Ipv4Addr::BROADCAST),
        None => {
            let found = dslink::discover(Ipv4Addr::BROADCAST, dslink::PORT)
                .map_err(|e| format!("Failed to look for a DS: {e}"))?;
            if found.is_none() {
                println!("No response from DS!");
                return Err(String::new());
            }
            found
        }
    };
    let address = address.ok_or("Invalid address")?;

    let program =
        fs::read(file).map_err(|e| format!("Failed to open {}: {e}", file.to_string_lossy()))?;
    let link = TcpStream::connect((address, dslink::PORT))
        .map_err(|e| format!("Connection to {address} failed: {e}"))?;
    dslink::send(link, &program, &line, |step| println!("{step}")).map_err(|e| e.to_string())
}

fn main() -> ExitCode {
    let mut args = std::env::args_os();
    let name = args.next().unwrap_or_default();
    let result = parse(args).and_then(|arguments| match arguments.rest.split_first() {
        Some((file, rest)) => run(arguments.address.as_deref(), file, rest),
        None => Err(format!(
            "Usage: {} [-a address] ndsfile",
            name.to_string_lossy()
        )),
    });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            if !message.is_empty() {
                eprintln!("{message}");
            }
            ExitCode::FAILURE
        }
    }
}
