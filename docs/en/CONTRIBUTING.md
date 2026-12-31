[中文](../../CONTRIBUTING.md) | English

# Contributing to PowerZ Link

## Reporting issues

Please include:

- PowerZ Link version or commit, OS, and meter firmware version.
- Connection path (USB direct, desktop LAN sharing, or `powerz-link run`) and sampling rate.
- Steps or command to reproduce, expected vs. actual result, and exact error output.
- For PD / PPS issues, the advertised profile, requested values, and relevant PD messages if available.

Strip serial numbers, private IPs, hostnames, or local paths before attaching screenshots, logs, or recordings.

## Submitting pull requests

Keep each PR focused on a single change. Briefly describe the cause, the change, and how you tested it (physical meter, simulated stream, or saved recording).

The desktop app and headless server share [Desktop/Cargo.toml](../../Desktop/Cargo.toml). Any protocol change must update both [Desktop/src/protocol.rs](../../Desktop/src/protocol.rs) and [Protocol.kt](../../Client/app/src/main/java/com/powerz/link/data/Protocol.kt) and verify matching encode/decode behavior.

Run the relevant checks before submitting:

```bash
cargo fmt --manifest-path Desktop/Cargo.toml --check
cargo clippy --locked --manifest-path Desktop/Cargo.toml --all-targets -- -D warnings
cargo test --locked --manifest-path Desktop/Cargo.toml
cargo test --locked --manifest-path Desktop/Cargo.toml --no-default-features
```

```powershell
cd Client
.\gradlew.bat :app:testDebugUnitTest :app:assembleDebug
```

Keep changes small and reviewable. Do not commit signing keys, local SDK config, build artifacts, or personal captures.
