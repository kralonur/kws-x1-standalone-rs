This is the flasher required for the two-stage firmware releases that start with firmware v0.13.0. One command handles both stages without a manual reconnect or a manufacturer flag.

## What's changed

- Release binaries now include the identity of the temporary USB installer. The flasher looks for a matching installer when the meter reboots and when resuming an interrupted transfer.
- A locally built flasher without an installer identity stops before writing a two-stage image. For custom builds, the flasher and USB unpacker must use the same identity.
- Standalone images still use the normal bootloader path.

@nieldk [flagged the prototype’s temporary manufacturer string](https://github.com/kralonur/kws-x1-standalone-rs/issues/28#issuecomment-6880990741) and @inuchanbt [explained why the shared USB identifiers needed review](https://github.com/kralonur/kws-x1-standalone-rs/issues/28#issuecomment-6906652289).

**Keep the meter connected until Overview appears.** When the second transfer finishes, the meter can still be writing the main firmware.

## Downloads

| Platform | Flasher | Checksum |
| --- | --- | --- |
| Windows x64 | [ZIP](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/flasher-v0.3.1/flasher-x86_64-pc-windows-msvc.zip) | [SHA-256](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/flasher-v0.3.1/flasher-x86_64-pc-windows-msvc.sha256) |
| Linux x64 | [tar.gz](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/flasher-v0.3.1/flasher-x86_64-unknown-linux-gnu.tar.gz) | [SHA-256](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/flasher-v0.3.1/flasher-x86_64-unknown-linux-gnu.sha256) |
| macOS, Apple silicon | [tar.gz](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/flasher-v0.3.1/flasher-aarch64-apple-darwin.tar.gz) | [SHA-256](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/flasher-v0.3.1/flasher-aarch64-apple-darwin.sha256) |
| macOS, Intel | [tar.gz](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/flasher-v0.3.1/flasher-x86_64-apple-darwin.tar.gz) | [SHA-256](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/flasher-v0.3.1/flasher-x86_64-apple-darwin.sha256) |

[Documentation](https://github.com/kralonur/kws-x1-standalone-rs/blob/flasher-v0.3.1/README.md) · Firmware images are distributed separately.

<details>
<summary><strong>Validation and testing</strong></summary>

The tagged release workflow passed 14 tests and produced packages for Windows, Linux and both Mac architectures.

[Release workflow](https://github.com/kralonur/kws-x1-standalone-rs/actions/runs/46331168656)

</details>

**Full changelog:** [v0.2.0 → v0.3.1](https://github.com/kralonur/kws-x1-standalone-rs/compare/flasher-v0.2.0...flasher-v0.3.1)
