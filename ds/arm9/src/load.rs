// SPDX-License-Identifier: GPL-2.0-or-later
// SPDX-FileCopyrightText: Copyright fincs, devkitPro
//! Takes a program from the computer.

use core::net::{Ipv4Addr, SocketAddrV4};

use calico::{
    abi::env::{BootParam, ENV_NDS_ARGV_MAGIC, EnvBootSrc},
    env::{APP_NDS_HEADER, APP_TWL_HEADER, ARGV_HEADER, BOOT_PARAM, EXTRA_INFO},
    hw::shared_field,
    pm, system, thread,
};
use dslink_rules::{
    DSI_HEADER_SIZE, Fault, Mismatch, NDS_HEADER_SIZE, Program, RESPONSE_DSI, Section, dsi_sections,
};
use dswifi::{Error, Socket, SocketType};
use nds::{print, println};

const PORT: u16 = 17491;

/// Main thread of the loader. It ends once a program is in place.
pub fn serve() -> i32 {
    while let Ok((socket, host)) = find_host() {
        if load(&socket, host).is_some() {
            pm::prepare_to_reset();
            break;
        }
    }
    0
}

/// Answers the search of the computer until it connects.
fn find_host() -> Result<(Socket, Ipv4Addr), Error> {
    let local = SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, PORT);
    let search = dswifi::socket(SocketType::Datagram)?;
    let listener = dswifi::socket(SocketType::Stream)?;
    search.bind(local)?;
    listener.bind(local)?;
    search.set_nonblocking(true)?;
    listener.set_nonblocking(true)?;
    listener.listen(2)?;

    loop {
        if let Ok((socket, host)) = listener.accept() {
            socket.set_nonblocking(false)?;
            return Ok((socket, *host.ip()));
        }
        let mut request = [0; 256];
        if let Ok((6, from)) = search.recv_from(&mut request) {
            // A lost answer is no problem, the computer asks again.
            let _ = search.send_to(b"bootds", SocketAddrV4::new(*from.ip(), PORT));
        }
        thread::wait_vblank();
    }
}

/// Fills `out` from the connection. With `progress`, the line above shows how far that got.
fn receive(socket: &Socket, out: &mut [u8], progress: bool) -> Option<()> {
    let total = out.len();
    let mut done = 0;
    while done < total {
        match socket.recv(&mut out[done..]) {
            Ok(0) => {
                println!("Error: host closed connection");
                return None;
            }
            Ok(count) => done += count,
            Err(error) => {
                println!("recv() fail: {error}");
                return None;
            }
        }
        if progress {
            let percent = done as u64 * 100 / total as u64;
            print!("\x1b[1A\x1b[27C{percent:3}%\n");
        }
    }
    Some(())
}

/// Memory of the program that is to come.
///
/// # Safety
///
/// The range must be free main RAM according to `dslink_rules`, or one of the header structures,
/// and the slice of an earlier call for it must be gone.
#[allow(unsafe_code)]
unsafe fn memory<'a>(section: Section) -> &'a mut [u8] {
    if section.size == 0 {
        return &mut [];
    }
    // SAFETY: the caller upholds the requirements. Main RAM has no invalid byte values.
    unsafe {
        core::slice::from_raw_parts_mut(section.address as usize as *mut u8, section.size as usize)
    }
}

fn check(name: &str, result: Result<(), Fault>) -> bool {
    match result {
        Ok(()) => return true,
        Err(Fault::Address) => println!("Invalid {name} load address"),
        Err(Fault::Size) => println!("{name} section is too large"),
    }
    false
}

#[allow(unsafe_code)]
fn receive_section(socket: &Socket, name: &str, section: Section) -> Option<()> {
    if section.size == 0 {
        return Some(());
    }
    println!("Reading {name} section...");
    // SAFETY: the section passed its check, and nothing else refers to that memory.
    receive(socket, unsafe { memory(section) }, true)
}

#[allow(unsafe_code)]
fn load(socket: &Socket, host: Ipv4Addr) -> Option<()> {
    println!("Host: {host}");
    println!("Reading NDS header...");
    // SAFETY: the structure is reserved for the header of the next program, and only this
    // function refers to it.
    let header: &mut [u8; NDS_HEADER_SIZE] = unsafe { &mut *APP_NDS_HEADER.as_ptr().cast() };
    receive(socket, header, false)?;
    // The rest of the first 512 bytes is not used.
    receive(socket, &mut [0; 0x200 - NDS_HEADER_SIZE], false)?;
    let program = Program::parse(header);

    let dsi = system::is_dsi_mode();
    match program.check_mode(dsi) {
        Ok(()) => {}
        Err(Mismatch::NoDsiSupport) => {
            println!(
                "Error:\nThis program is not compatible\nwith TWL mode. Switching to NTR\n\
                 mode is not implemented yet."
            );
            return None;
        }
        Err(Mismatch::DsiOnly) => {
            println!("Error:\nThis program can only run on a\nDSi in TWL mode.");
            return None;
        }
    }

    let (arm9, arm7) = (program.arm9, program.arm7);
    println!("arm9  addr:{:08X} size:{:X}", arm9.address, arm9.size);
    println!("arm7  addr:{:08X} size:{:X}", arm7.address, arm7.size);
    let response = if !check("arm9", program.check_arm9()) {
        1
    } else if !check("arm7", program.check_arm7()) {
        2
    } else if dsi {
        RESPONSE_DSI
    } else {
        0
    };
    socket.send(&response.to_le_bytes()).ok()?;
    if response & 0xFFFF != 0 {
        return None;
    }

    let mut dsi_parts = None;
    if response & RESPONSE_DSI != 0 {
        println!("Reading DSi header...");
        // SAFETY: as for the other header, which lies elsewhere.
        let twl: &mut [u8; DSI_HEADER_SIZE] = unsafe { &mut *APP_TWL_HEADER.as_ptr().cast() };
        receive(socket, twl, false)?;
        if twl[..NDS_HEADER_SIZE] != header[..] {
            println!("Error:\nDSi & NDS headers do not match");
            return None;
        }
        match dsi_sections(twl) {
            Ok((arm9i, arm7i)) => {
                println!("arm9i addr:{:08X} size:{:X}", arm9i.address, arm9i.size);
                println!("arm7i addr:{:08X} size:{:X}", arm7i.address, arm7i.size);
                dsi_parts = Some((arm9i, arm7i));
            }
            Err((name, fault)) => {
                check(name, Err(fault));
                return None;
            }
        }
    }

    let arm7 = Section {
        address: program.arm7_load_address(),
        ..arm7
    };
    receive_section(socket, "ARM7", arm7)?;
    receive_section(socket, "ARM9", arm9)?;
    if let Some((arm9i, arm7i)) = dsi_parts {
        receive_section(socket, "ARM7i", arm7i)?;
        receive_section(socket, "ARM9i", arm9i)?;
    }

    println!("Reading command line...");
    let room = program.command_line();
    let mut length = [0; 4];
    receive(socket, &mut length, false)?;
    let length = u32::from_le_bytes(length);
    if length > room.size {
        return None;
    }
    let line = Section {
        size: length,
        ..room
    };
    // SAFETY: the room behind the ARM9 binary is free.
    receive(socket, unsafe { memory(line) }, false)?;

    shared_field!(ARGV_HEADER, magic).write(ENV_NDS_ARGV_MAGIC);
    shared_field!(ARGV_HEADER, args_str).write(line.address);
    shared_field!(ARGV_HEADER, args_str_size).write(line.size);
    shared_field!(ARGV_HEADER, dslink_host_ipv4).write(u32::from_le_bytes(host.octets()));

    BOOT_PARAM.write(BootParam {
        boot_src: EnvBootSrc::Wireless as u16,
        _pad_0x02: [0; _],
    });
    shared_field!(EXTRA_INFO, pm_chainload_flag).write(1);

    println!("Taking the plunge");
    Some(())
}
