// SPDX-License-Identifier: GPL-2.0-or-later
// SPDX-FileCopyrightText: Copyright fincs, devkitPro
//! Waits for a program from the computer, puts it into memory and starts it.

#![no_std]
#![no_main]

mod load;

use calico::{
    pm,
    regs::{REG_DISPCNT_A, REG_DISPCNT_B, REG_VRAMCNT_A},
    system,
    thread::{self, MAIN_PRIO},
};
use nds::{
    background::{Background, BgFormat, TextSize},
    color::Color,
    console::{self, Console, Font},
    input::{self, Buttons, KEY_START},
    print, println,
    video::{DisplayControl, Engine, VideoMode},
    vram::Banks,
};

nds::entry!(main);

/// All of bank A.
const VRAM_SIZE: u32 = 128 * 1024;

fn main() {
    // The next program lands where the heap would be, so nothing may allocate.
    let _ = system::take_heap();
    let banks = Banks::take().expect("this is the only place that takes them");
    let memory = banks.a.main_background(0).leak();
    Engine::Main.set_mode(VideoMode::Mode0, DisplayControl::empty());
    Engine::Sub.set_mode(VideoMode::Mode0, DisplayControl::empty());
    let format = BgFormat::Text4bpp(TextSize::S256x256);
    let background = Background::new(memory, 0, format, 4, 0);
    console::select(Some(Console::new(&background, Some(&Font::DEFAULT))));
    let backdrop = Color::rgb(7, 14, 21);
    Engine::Main.set_backdrop(backdrop);
    Engine::Sub.set_backdrop(backdrop);

    let mode = if system::is_dsi_mode() { "TWL" } else { "NTR" };
    println!("dslink started in {mode} mode");
    println!("Developed by devkitPro\n");
    print!("Connecting to Wi-Fi... ");

    match dswifi::connect() {
        Ok(()) => {
            println!("[OK]\n\n  DS IP: {}\n", dswifi::ip_config().address);
            static STACK: thread::Stack<8192> = thread::Stack::new();
            // The thread ends by itself, nobody waits for it.
            thread::spawn(&STACK, MAIN_PRIO + 1, load::serve)
                .map(drop)
                .expect("the stack is free");
        }
        Err(_) => println!(
            "[FAIL]\n\n\
             Make sure your Nintendo WFC\n\
             settings are correct, and that\n\
             a configured Access Point is\n\
             in range of your Nintendo DS.\n"
        ),
    }
    println!("Push START to exit");

    let mut buttons = Buttons::default();
    while pm::main_loop() {
        thread::wait_vblank();
        input::scan(&mut buttons);
        if buttons.down() & KEY_START != 0 {
            break;
        }
    }

    // The next program expects the video hardware as it was before this one.
    console::select(None);
    REG_DISPCNT_A.write(0);
    REG_DISPCNT_B.write(0);
    for engine in [Engine::Main, Engine::Sub] {
        for color in engine.background_palette() {
            color.set(0);
        }
    }
    for cell in memory.cells(0, VRAM_SIZE).expect("bank A is mapped") {
        cell.set(0);
    }
    REG_VRAMCNT_A.write(0);
}
