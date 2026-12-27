The flasher now checks the bootloader’s control-response checksums and gives the meter time to finish programming before requesting final verification.

## What's changed

- A response with an invalid checksum stops the transfer rather than allowing the next command to proceed.
- Added a 250 ms pause after erasing and a 1 second pause before the final read-back check.
- The image validator and flasher share the same transfer size and erase limits.

This release supports standalone firmware images. For two-stage firmware starting with v0.13.0, use [flasher v0.3.1](https://github.com/kralonur/kws-x1-standalone-rs/releases/tag/flasher-v0.3.1) or newer.

## Downloads

| Platform | Flasher | Checksum |
| --- | --- | --- |
| Windows x64 | [ZIP](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/flasher-v0.1.1/flasher-x86_64-pc-windows-msvc.zip) | [SHA-256](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/flasher-v0.1.1/flasher-x86_64-pc-windows-msvc.sha256) |
| Linux x64 | [tar.gz](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/flasher-v0.1.1/flasher-x86_64-unknown-linux-gnu.tar.gz) | [SHA-256](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/flasher-v0.1.1/flasher-x86_64-unknown-linux-gnu.sha256) |
| macOS, Apple silicon | [tar.gz](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/flasher-v0.1.1/flasher-aarch64-apple-darwin.tar.gz) | [SHA-256](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/flasher-v0.1.1/flasher-aarch64-apple-darwin.sha256) |
| macOS, Intel | [tar.gz](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/flasher-v0.1.1/flasher-x86_64-apple-darwin.tar.gz) | [SHA-256](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/flasher-v0.1.1/flasher-x86_64-apple-darwin.sha256) |

[Documentation](https://github.com/kralonur/kws-x1-standalone-rs/blob/flasher-v0.1.1/README.md) · Firmware images are distributed separately.

<details>
<summary><strong>Validation and testing</strong></summary>

Linux flashing passed final verification with both project and stock firmware. A Windows GNU cross-build was also tested. Those results did not cover the packaged Windows MSVC or macOS binaries.

[Release workflow](https://github.com/kralonur/kws-x1-standalone-rs/actions/runs/38077645972)

</details>

**Full changelog:** [v0.1.0 → v0.1.1](https://github.com/kralonur/kws-x1-standalone-rs/compare/flasher-v0.1.0...flasher-v0.1.1)
