# dslink-oxide

[![Sponsor](https://img.shields.io/badge/Sponsor-DevYukine-EA4AAA?logo=githubsponsors&logoColor=white)](https://github.com/sponsors/DevYukine)

dslink-oxide sends homebrew to a Nintendo DS over Wi-Fi and starts it there, a Rust rewrite of [dslink](https://github.com/devkitPro/dslink).

[Install](#install) · [Quick start](#quick-start) · [Options](#options) · [Development](#development)

| Feature | What is there |
| --- | --- |
| Computer program | `dslink`, which finds a waiting DS on the local network and sends a `.nds` file with its arguments |
| DS program | `ds/`, which waits for the computer, receives the program and starts it |
| DSi programs | The DSi header and DSi parts are sent when the console is in DSi mode |
| Host address | The started program gets the address of the computer and its command line |

## Install

You need [rustup](https://rustup.rs), which reads `rust-toolchain.toml` and gets the toolchain.

```sh
# the computer program, into ~/.cargo/bin
cargo install --locked --git https://github.com/homebrew-oxide/dslink-oxide dslink
# packs the DS program
cargo install --locked --git https://github.com/homebrew-oxide/ndstool-oxide ndstool
```

## Quick start

Build the DS program and pack it with `ndstool` of [ndstool-oxide](https://github.com/homebrew-oxide/ndstool-oxide):

```sh
git clone https://github.com/homebrew-oxide/dslink-oxide
cd dslink-oxide/ds
# the two processors of the DS
cargo build-arm9 --release
cargo build-arm7 --release
# one file for the flash card
ndstool -c dslink.nds -9 target/armv5te-none-eabi/release/dslink-arm9 -7 target/thumbv4t-none-eabi/release/dslink-arm7
```

Start `dslink.nds` on the console. It uses the Wi-Fi connections saved in the system settings and shows its IP address. Then send a program from the computer:

```sh
dslink program.nds
```

Press START on the DS to leave without receiving anything.

## Options

```text
dslink [-a address] file.nds [arguments]
```

| Option | Use it to |
| --- | --- |
| `-a address` | Send to this IPv4 address instead of searching the network |
| `arguments` | Pass a command line to the program on the DS |

The computer and the DS talk on port 17491, UDP for the search and TCP for the program. Options must come before the file name.

The computer program sends the same bytes as the original. The DS program is tested in the melonDS emulator only, not on a console. It connects to Wi-Fi there, and a recorded transfer loads and starts, but the emulator takes no incoming connections, so a transfer over the network is untested. A DSi program cannot be started from DS mode, and a DS program cannot be started from DSi mode.

## Development

```sh
cargo test
```

This tests the computer program. Run the same command in `ds/` for the rules of what the DS program accepts.

To build against local checkouts of the libraries of the DS program, pass `cargo --config <file>` with a `[patch."https://github.com/homebrew-oxide/<name>"]` table for each that names the paths of its crates, and do not commit the resulting `Cargo.lock`.

## Built with

- **[calico-oxide](https://github.com/homebrew-oxide/calico-oxide)**: system layer of both processors
- **[libnds-oxide](https://github.com/homebrew-oxide/libnds-oxide)**: screen output of the DS program
- **[dswifi-oxide](https://github.com/homebrew-oxide/dswifi-oxide)**: Wi-Fi

## Contributing

Issues and changes are welcome. Use [Conventional Commits](https://www.conventionalcommits.org), and run `cargo test`, `cargo clippy` and `cargo fmt` first.

## License

[GPL-2.0-or-later](LICENSE). [NOTICE](NOTICE) names the upstream version.

## Acknowledgments

[dslink](https://github.com/devkitPro/dslink) by the devkitPro team.
