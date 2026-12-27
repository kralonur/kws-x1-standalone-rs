The flasher now retries once if the bootloader accepts every data batch but fails the final image check. This addresses the intermittent verification failure that @nervous-inhuman documented with macOS flashing logs in [#2](https://github.com/kralonur/kws-x1-standalone-rs/issues/2).

## What's changed

- Only **final verification code 4** triggers the retry. The flasher repeats the full erase and write using the same approved image.
- If verification fails a second time, the flasher stops and explains how to return to bootloader mode. It sends the reboot command only after acceptance.
- Other transport and protocol errors still stop immediately. The bootloader itself is not erased.

This version handles standalone firmware images. For two-stage firmware starting with v0.13.0, use [flasher v0.3.1](https://github.com/kralonur/kws-x1-standalone-rs/releases/tag/flasher-v0.3.1) or newer.

## Downloads

| Platform | Flasher | Checksum |
| --- | --- | --- |
| Windows x64 | [ZIP](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/flasher-v0.1.2/flasher-x86_64-pc-windows-msvc.zip) | [SHA-256](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/flasher-v0.1.2/flasher-x86_64-pc-windows-msvc.sha256) |
| Linux x64 | [tar.gz](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/flasher-v0.1.2/flasher-x86_64-unknown-linux-gnu.tar.gz) | [SHA-256](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/flasher-v0.1.2/flasher-x86_64-unknown-linux-gnu.sha256) |
| macOS, Apple silicon | [tar.gz](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/flasher-v0.1.2/flasher-aarch64-apple-darwin.tar.gz) | [SHA-256](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/flasher-v0.1.2/flasher-aarch64-apple-darwin.sha256) |
| macOS, Intel | [tar.gz](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/flasher-v0.1.2/flasher-x86_64-apple-darwin.tar.gz) | [SHA-256](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/flasher-v0.1.2/flasher-x86_64-apple-darwin.sha256) |

[Documentation](https://github.com/kralonur/kws-x1-standalone-rs/blob/flasher-v0.1.2/README.md) · Firmware images are distributed separately.

<details>
<summary><strong>Validation and testing</strong></summary>

All four published checksum files match the archive digests recorded by GitHub.

[Release workflow](https://github.com/kralonur/kws-x1-standalone-rs/actions/runs/38913826263)

</details>

**Full changelog:** [v0.1.1 → v0.1.2](https://github.com/kralonur/kws-x1-standalone-rs/compare/flasher-v0.1.1...flasher-v0.1.2)
