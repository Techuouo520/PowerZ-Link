[中文](../../README.markdown) | English

# PowerZ Link

Unofficial desktop and Android client for the POWER-Z KM003C USB power meter.

Connect over USB or monitor over LAN, with live charts, USB PD decoding, PPS control, E-Marker reads, and session playback.

| Component | Description |
|---|---|
| [Desktop](../../Desktop/) | Multi-meter view, curve analysis, PD messages, PPS / E-Marker, `.pzl` recording and CSV export |
| [CLI](../../Desktop/src/cli.rs) | List meters, single reading, headless server, remote watch (built into the desktop executable) |
| [Android](../../Client/) | USB direct and LAN monitoring, curves, PD messages and trigger control |

![PowerZ Link](../assets/preview.png)

## Release

Prebuilt binaries:

https://github.com/Techuouo520/PowerZ-Link/releases

On Windows, `powerz-link.exe` includes the desktop UI, CLI and server. Android uses the APK.

## Usage

Connect the meter's **HID** port with a USB data cable (Android direct USB requires Android 12+ with OTG).

On Windows, run `powerz-link.exe` to open the desktop UI. High-speed Vendor capture and E-Marker reads need WinUSB on interface 0; otherwise it falls back to HID.

To monitor from a phone over LAN, turn on LAN sharing in desktop settings or start the CLI server. The Android app discovers servers automatically, or you can enter the IP and port directly. Desktop sharing is read-only by default. The LAN protocol is unencrypted, so keep it on a local network.

### Command line

List meters or take one HID reading:

```powershell
.\powerz-link.exe ls
.\powerz-link.exe read
```

Start a headless server (`-r` disables remote trigger and sample-rate changes):

```powershell
.\powerz-link.exe run -r -s 50
```

Check status or watch live readings:

```powershell
.\powerz-link.exe stat
.\powerz-link.exe watch -b 192.168.1.10 -p 47820
```

Open a `.pzl` recording:

```powershell
.\powerz-link.exe session.pzl
```

Common options (see `--help` for the full list):

| Option | Description |
|---|---|
| `-i`, `--serial` | Select meter by serial number |
| `-m`, `--mode` | USB mode: `auto`, `vendor`, `hid` (default `auto`) |
| `-s`, `--sps` | Vendor sample rate: `2`, `10`, `50`, `1000` (default `50`) |
| `-b`, `--bind` | Listen address for `run`, or target address for `stat` / `watch` |
| `-p`, `--port` | TCP port (default `47820`) |
| `-d`, `--discovery-port` | UDP discovery port (default `47821`, `-D` to disable) |
| `-r`, `--read-only` | Read-only mode, blocks remote control |

## Building

```bash
git clone https://github.com/Techuouo520/PowerZ-Link.git
cd PowerZ-Link
```

Desktop and server (Rust 1.97+, MSVC toolchain on Windows):

```bash
cargo build --release --locked --manifest-path Desktop/Cargo.toml
cargo test --locked --manifest-path Desktop/Cargo.toml
```

Headless server only:

```bash
cargo build --release --locked --no-default-features --manifest-path Desktop/Cargo.toml --target-dir Desktop/target/headless
```

Android (JDK 17, Android SDK 37):

```powershell
cd Client
.\gradlew.bat :app:assembleDebug :app:testDebugUnitTest
```

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md) for issue-report and pull-request requirements.

## Credits

- [km003c-lib](https://github.com/okhsunrog/km003c-rs): KM003C communication and PD decoding
- [egui](https://github.com/emilk/egui) / [wgpu](https://github.com/gfx-rs/wgpu): desktop UI
- Jetpack Compose / Miuix: Android UI

## License

GNU General Public License v3.0.

See [LICENSE](../../LICENSE) for details.
