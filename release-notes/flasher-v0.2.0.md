The flasher can now install a firmware image in two stages over the same USB connection. This allows larger builds to fit without asking you to flash two separate files.

> **Compatibility**
>
> For public two-stage firmware releases starting with firmware v0.13.0, use [flasher v0.3.1](https://github.com/kralonur/kws-x1-standalone-rs/releases/tag/flasher-v0.3.1) or newer. This version introduced the transfer protocol for earlier builds.

## What's changed

- **Automatic handoff:** after the bootloader accepts the first stage, the flasher waits for the temporary USB installer and sends the remaining data. Standalone images still use one stage.
- **Progress and recovery:** the flasher shows which stage is running and can resume a waiting installer with the same image. It stops if the connected devices make the starting point ambiguous.
- **Packaging:** the packer keeps the standalone layout when it fits and can switch to two stages when it does not.

Related: [#32](https://github.com/kralonur/kws-x1-standalone-rs/pull/32) · [#33](https://github.com/kralonur/kws-x1-standalone-rs/pull/33)

@nieldk contributed the USB installer and initial two-stage transfer in #32. @inuchanbt [tested the prototype on Windows 11](https://github.com/kralonur/kws-x1-standalone-rs/issues/28#issuecomment-6907165056) and confirmed that the meter started without a manual reconnect.

## Downloads

| Platform | Flasher | Checksum |
| --- | --- | --- |
| Windows x64 | [ZIP](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/flasher-v0.2.0/flasher-x86_64-pc-windows-msvc.zip) | [SHA-256](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/flasher-v0.2.0/flasher-x86_64-pc-windows-msvc.sha256) |
| Linux x64 | [tar.gz](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/flasher-v0.2.0/flasher-x86_64-unknown-linux-gnu.tar.gz) | [SHA-256](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/flasher-v0.2.0/flasher-x86_64-unknown-linux-gnu.sha256) |
| macOS, Apple silicon | [tar.gz](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/flasher-v0.2.0/flasher-aarch64-apple-darwin.tar.gz) | [SHA-256](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/flasher-v0.2.0/flasher-aarch64-apple-darwin.sha256) |
| macOS, Intel | [tar.gz](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/flasher-v0.2.0/flasher-x86_64-apple-darwin.tar.gz) | [SHA-256](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/flasher-v0.2.0/flasher-x86_64-apple-darwin.sha256) |

[Documentation](https://github.com/kralonur/kws-x1-standalone-rs/blob/flasher-v0.2.0/README.md) · Firmware images are distributed separately.

<details>
<summary><strong>Validation and testing</strong></summary>

The tagged release workflow passed 14 tests and produced packages for Windows, Linux and both Mac architectures.

[Release workflow](https://github.com/kralonur/kws-x1-standalone-rs/actions/runs/44420300474)

</details>

<details>
<summary><strong>Merged pull requests (2)</strong></summary>

| PR | Description |
| --- | --- |
| [#32](https://github.com/kralonur/kws-x1-standalone-rs/pull/32) | Add USB transfer of the upper firmware region by [@nieldk](https://github.com/nieldk) |
| [#33](https://github.com/kralonur/kws-x1-standalone-rs/pull/33) | Select the two-stage layout when needed and check the handoff |

</details>

**Full changelog:** [v0.1.2 → v0.2.0](https://github.com/kralonur/kws-x1-standalone-rs/compare/flasher-v0.1.2...flasher-v0.2.0)
