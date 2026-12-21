<div align="center">

<img src="docs/icon.png" alt="FT Fetch Icon" width="128" height="128" />

# FT Fetch

**Privacy-First Linux System Information Fetch for FT Linux**

[![Platform](https://img.shields.io/badge/Platform-Linux-FCC624?logo=linux&logoColor=black)](https://www.kernel.org/)
[![Language](https://img.shields.io/badge/Language-Rust-000000?logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![Open Source](https://img.shields.io/badge/Open%20Source-GitHub-181717?logo=github)](https://github.com/FT-OS/ft-fetch)
[![Version](https://img.shields.io/badge/Version-0.1.0-E2E2E2)](Cargo.toml)
[![Privacy](https://img.shields.io/badge/Privacy-Local%20Only-06B6D4)](#privacy--local-first-design)

</div>

---

## Overview

**FT Fetch** is a lightweight, privacy-first system information utility for FT Linux and compatible Linux environments. It gathers a local snapshot of operating-system, kernel, CPU, GPU, memory, storage, desktop-session, and FT service information, then presents it in a Fastfetch-style terminal layout with the FT ASCII logo.

FT Fetch works locally. It does not upload system information to a cloud service, and its default human-readable output avoids usernames, hostnames, home-directory paths, IP addresses, serial numbers, and UUIDs. A stable `ft-fetch/1` JSON format is available for scripts and other FT tools.

## Key Features

- **Fastfetch-style output** — FT logo on the left, system information vertically centered on the right.
- **System overview** — OS release, kernel, architecture, uptime, boot mode, and init process.
- **Hardware summary** — CPU model and thread count, graphics vendor, RAM, and swap.
- **Storage information** — total and available space on the root filesystem.
- **Desktop session** — desktop environment, display protocol, and shell.
- **FT integration** — optional status for the FT package daemon, native package count, and LUMA socket.
- **Machine-readable output** — documented `ft-fetch/1` JSON schema.
- **Terminal-aware presentation** — color is enabled only for interactive terminals; narrow terminals use a stacked layout.

## Preview

```text
                                                       
                     +++++++++++++++#+                 
                  ++++++++++++#######+                 
                 ++++++++###########                   FT Linux 0.1.0
               ++++++##++                              OS            FT Linux
               +++###+                                 Kernel        6.x.x (x86_64)
              ++####+                                  Uptime        2h 34m
              +#############                           Boot / Init   UEFI / systemd
             +#############                            CPU           Processor model (8 threads)
          +++++++#######+++++++##++#####+              GPU           Intel
         ++++++###########################+            Memory        4096 / 8192 MiB; swap 2048 MiB
         +++++#####++++++++++######+++++++             Disk (/)      120000 / 256000 MiB free
             +#####         +######                    Desktop       KDE (Wayland)
            ++####+         +#####                     Shell         bash
            +++###         +#####+                     FT            540 pkgs · daemon online
           ++++###         +#####                      LUMA          socket present
           +++###+        +#####+                      
          -++###+         +#####                       
          ++#++           #####+                       
```

*Illustrative layout only. Values depend on the host system.*

## Build

### Requirements

- Linux
- Rust toolchain (stable)
- Cargo

### Compile

```bash
git clone https://github.com/FT-OS/ft-fetch.git
cd ft-fetch
cargo build --release
```

The binary is created at `target/release/ft-fetch`.

To install it system-wide:

```bash
sudo install -Dm755 target/release/ft-fetch /usr/local/bin/ft-fetch
```

## Usage

```bash
ft-fetch
ft-fetch --json
ft-fetch --minimal
ft-fetch --logo
ft-fetch --no-logo
ft-fetch --plain
ft-fetch --no-color
ft-fetch --version
ft-fetch --help
```

| Option | Description |
|---|---|
| `--json` | Print the `ft-fetch/1` JSON document without ANSI colors. |
| `--minimal` | Show only OS, kernel, hardware, and system sections. |
| `--logo` | Show the FT ASCII logo (default). |
| `--no-logo` | Hide the FT ASCII logo. |
| `--plain` | Disable ANSI color output. |
| `--no-color` | Disable ANSI color output. |
| `--version`, `-v` | Print the installed version. |
| `--help`, `-h` | Show command help. |

## JSON Output

JSON mode emits a versioned document with the following top-level fields:

```json
{
  "schema": "ft-fetch/1",
  "generated_by": "ft-fetch 0.1.0",
  "sections": {
    "os": {},
    "kernel": {},
    "system": {},
    "hardware": {},
    "storage": {},
    "session": {},
    "kernels": {},
    "ft": {}
  }
}
```

Sections that depend on files or services available on the host may contain empty, missing, or unavailable values.

## Privacy — Local-First Design

FT Fetch reads local Linux interfaces such as `/etc/os-release`, `/proc`, `/sys`, and selected FT service paths. It does not make network requests or send telemetry to a remote endpoint. Its human-readable output does not print usernames, hostnames, home paths, IP addresses, serial numbers, or UUIDs. GPU reporting uses the vendor and device identifier only; it does not enumerate installed packages.

The FT package database is read only to report a package count. The package list itself is not printed.

## License

MIT — see [LICENSE](LICENSE).
