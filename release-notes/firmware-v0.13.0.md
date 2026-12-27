Record a charging session on the meter, then export the voltage, current and captured USB PD traffic to a computer. No computer connection is needed during recording.

[Download firmware](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/firmware-v0.13.0/firmware.X1C) · [Checksums](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/firmware-v0.13.0/SHA256SUMS) · [Documentation](https://github.com/kralonur/kws-x1-standalone-rs/blob/firmware-v0.13.0/README.md)

> **Before updating**
>
> This is the first two-stage firmware release. Use [flasher v0.3.1](https://github.com/kralonur/kws-x1-standalone-rs/releases/tag/flasher-v0.3.1) or newer and keep USB connected through both stages until Overview appears. No manufacturer flag is needed.

## Charging Logs

Recording is off on a fresh install. Start or stop it in **Settings → Charging Logs**, or hold **Left + Right** for half a second. Once enabled, recording starts a new session after a power cycle and stays enabled until you stop it.

| Overview | Meaning |
| --- | --- |
| `REC` | Recording is active. |
| `REC V/I` | USB PD storage is full. Voltage and current recording continues. |
| `LOG FULL` | No more space is available for recording, or the session limit has been reached. |

### Exporting a session

Disconnect the load, move the slider to **OFF/PASS** and hold **Left + Right** while connecting the meter to a computer. The read-only **CHARGE LOG** drive contains voltage and current CSVs, separate files for captured PD traffic, storage status and the raw journal.

Copy the files before clearing the meter. Clearing logs requires recording to be stopped and a separate confirmation.

@michalderkacz proposed logging significant changes, shared a four-hour charging trace and tested paired voltage and PD logs. @inuchanbt prototyped selective logging and checked the exported minimum voltage and peak current on Windows.

Related: [#30](https://github.com/kralonur/kws-x1-standalone-rs/issues/30) · [Charging Logs guide](https://github.com/kralonur/kws-x1-standalone-rs/blob/firmware-v0.13.0/README.md#charging-logs)

## Firmware packaging

The flasher can transfer the remaining firmware over USB after the bootloader accepts the first stage. Both stages use a single `firmware.X1C` file, without a manual reconnect. [#32](https://github.com/kralonur/kws-x1-standalone-rs/pull/32) · [#33](https://github.com/kralonur/kws-x1-standalone-rs/pull/33)

@nieldk contributed the USB installer in #32, making the two-stage update possible.

The [community reviews](https://github.com/kralonur/kws-x1-standalone-rs/blob/firmware-v0.13.0/README.md#community-reviews) include hands-on guides by @tomoca2 covering earlier firmware and the port check.

<details>
<summary><strong>Validation and testing</strong></summary>

The release workflow passed 20 tests, the image audit and the flasher dry run.

**SHA-256 of `firmware.X1C`**

```text
41f6092551560ec68a5b90d9d590f51cc88a821d1a0ddfa723c5c5058cf3aca8
```

[Release workflow](https://github.com/kralonur/kws-x1-standalone-rs/actions/runs/46332911856)

</details>

<details>
<summary><strong>Merged pull requests (2)</strong></summary>

| PR | Description |
| --- | --- |
| [#32](https://github.com/kralonur/kws-x1-standalone-rs/pull/32) | Add USB transfer of the upper firmware region by [@nieldk](https://github.com/nieldk) |
| [#33](https://github.com/kralonur/kws-x1-standalone-rs/pull/33) | Select the two-stage layout when needed and check the handoff |

</details>

**Full changelog:** [v0.12.0 → v0.13.0](https://github.com/kralonur/kws-x1-standalone-rs/compare/firmware-v0.12.0...firmware-v0.13.0)
