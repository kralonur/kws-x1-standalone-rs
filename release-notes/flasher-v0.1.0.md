The first standalone flasher release replaces the Python flashing tool with a Rust command-line application for Windows, Linux and macOS. The downloadable binaries do not require Python or a Rust toolchain.

> **Compatibility**
>
> This version is for standalone firmware images. For two-stage firmware starting with v0.13.0, use [flasher v0.3.1](https://github.com/kralonur/kws-x1-standalone-rs/releases/tag/flasher-v0.3.1) or newer.

## Highlights

- **Offline image checks:** `--dry-run` validates the firmware image and its expected SHA-256 without opening a USB device.
- **Device selection:** `--info` queries the connected meter’s mode. If several matching USB paths are present, `--device` lets you select the intended one.
- **Verified transfer:** the flasher checks bootloader mode, writes the application in batches and waits for final acceptance before requesting a reboot.

The flasher takes a `.X1C` image and an independently confirmed SHA-256. The checksums below apply to the flasher archives, not to firmware images.

## Downloads

| Platform | Flasher | Checksum |
| --- | --- | --- |
| Windows x64 | [ZIP](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/flasher-v0.1.0/flasher-x86_64-pc-windows-msvc.zip) | [SHA-256](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/flasher-v0.1.0/flasher-x86_64-pc-windows-msvc.sha256) |
| Linux x64 | [tar.gz](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/flasher-v0.1.0/flasher-x86_64-unknown-linux-gnu.tar.gz) | [SHA-256](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/flasher-v0.1.0/flasher-x86_64-unknown-linux-gnu.sha256) |
| macOS, Apple silicon | [tar.gz](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/flasher-v0.1.0/flasher-aarch64-apple-darwin.tar.gz) | [SHA-256](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/flasher-v0.1.0/flasher-aarch64-apple-darwin.sha256) |
| macOS, Intel | [tar.gz](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/flasher-v0.1.0/flasher-x86_64-apple-darwin.tar.gz) | [SHA-256](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/flasher-v0.1.0/flasher-x86_64-apple-darwin.sha256) |

[Documentation](https://github.com/kralonur/kws-x1-standalone-rs/blob/flasher-v0.1.0/README.md) · Firmware images are distributed separately.

<details>
<summary><strong>Validation and testing</strong></summary>

All four published checksum files match the archive digests recorded by GitHub.

[Release workflow](https://github.com/kralonur/kws-x1-standalone-rs/actions/runs/38054366919)

</details>

**Full history:** [flasher-v0.1.0](https://github.com/kralonur/kws-x1-standalone-rs/commits/flasher-v0.1.0)
