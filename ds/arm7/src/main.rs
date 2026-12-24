// SPDX-License-Identifier: GPL-2.0-or-later
// SPDX-FileCopyrightText: Copyright fincs, devkitPro
//! Serves the wireless hardware, the clock and power management for the ARM9.

#![no_std]
#![no_main]

use calico::{
    abi::{irq::IRQ_VBLANK, lcd::DISPSTAT_IE_VBLANK},
    env, irq, keypad, lcd, pm, rtc, thread, wlmgr,
};

calico::entry!(main);

fn main() {
    env::read_nvram_settings();
    keypad::start_ext_server().expect("nothing else runs");
    lcd::set_irq_mask(DISPSTAT_IE_VBLANK, DISPSTAT_IE_VBLANK);
    irq::enable(IRQ_VBLANK);
    rtc::init();
    // Without a clock the program still works.
    let _ = rtc::sync_time();
    pm::init();
    wlmgr::start_server(thread::MAIN_PRIO - 8).expect("nothing else runs");

    while pm::main_loop() {
        thread::wait_vblank();
    }
}

// The wireless drivers leave no room in WRAM for the code that formats a message.
#[panic_handler]
fn panic(_info: &core::panic::PanicInfo) -> ! {
    loop {
        calico::bios::halt();
    }
}
