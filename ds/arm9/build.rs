// SPDX-License-Identifier: GPL-2.0-or-later

fn main() {
    // The program that arrives goes to the start of main RAM, so this one moves out of the way.
    println!("cargo::rustc-link-arg-bins=-Tds9.ld");
    println!("cargo::rustc-link-arg-bins=--section-start=.crt0=0x02300000");
}
