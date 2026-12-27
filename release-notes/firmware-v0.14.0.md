Save a meter screen without reaching for a camera. Page snapshots capture readings and scan results for review on a computer, and compressed USB PD logs make better use of the available storage.

[Download firmware](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/firmware-v0.14.0/firmware.X1C) · [Checksums](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/firmware-v0.14.0/SHA256SUMS) · [Flashing guide](https://github.com/kralonur/kws-x1-standalone-rs/blob/firmware-v0.14.0/docs/flashing.md) · [Meter guide](https://github.com/kralonur/kws-x1-standalone-rs/blob/firmware-v0.14.0/docs/meter-guide.md)

> **Before updating**
>
> Copy the entire CHARGE LOG drive before flashing. v0.14.0 uses one former log sector for firmware, so the update can overwrite data. It cannot export older PD logs, and older firmware cannot export the new compressed PD logs. Use [flasher v0.3.1](https://github.com/kralonur/kws-x1-standalone-rs/releases/tag/flasher-v0.3.1) or newer.

## Highlights

- Hold **OK + Right** for half a second to save a snapshot, even when recording is off.
- Save every row of a Charger, Cable, PD Session or System page, including results that are off screen.
- Inspect charging logs and snapshots in a local browser viewer without uploading the files.

## What's changed

### Page snapshots

Run the scan or cable read first, then save the results. The meter confirms with `SNAPSHOT SAVED`. A snapshot records what the meter knows at that moment, not a photograph of the display.

- The viewer can redraw saved values and produce a full-length image of a scrollable page. Graph and Ripple snapshots preserve the on-screen text rather than the waveform.
- Snapshots are stored in `STORAGE.BIN` separately from recording sessions. The meter reserves space for recording before accepting another snapshot.
- A damaged snapshot no longer prevents the remaining snapshots from being exported. **Clear Logs also removes snapshots.**

@inuchanbt proposed screen capture and tested a prototype during PD negotiation. @nieldk measured the prototype’s memory use, and @tomoca2 tried it while checking laptop ports. The version shipped here saves page data for redraw on a computer rather than storing bitmap files on the meter.

Related: [#28](https://github.com/kralonur/kws-x1-standalone-rs/issues/28) · [#39](https://github.com/kralonur/kws-x1-standalone-rs/pull/39)

### Charging logs and viewer

- USB PD traffic is stored in compressed blocks. The read-only export volume makes room for the expanded CSV files, `STATUS.TXT` and `STORAGE.BIN`. [#39](https://github.com/kralonur/kws-x1-standalone-rs/pull/39)
- The [local web viewer](https://github.com/kralonur/kws-x1-standalone-rs/tree/firmware-v0.14.0/web) reads the exported journal and CSV files in the browser. It shares its decoder and screen rendering code with the command-line tools. [#40](https://github.com/kralonur/kws-x1-standalone-rs/pull/40)
- If old PD sectors remain after upgrading, **Info → System → Charging Logs** shows `OLD LOG FORMAT - CLEAR`. Verify your backup before clearing them.

### Cable, display and documentation

- Cable queries retain alternate-mode replies when a device reports supported modes across multiple pages. @Igenmama2K reported the repeated reads when scrolling back in #29.
- Ripple peak numbers stack when their labels would otherwise overlap.
- @paulcarroty added Linux USB permission rules for the bootloader and temporary installer to the flashing guide in #38.

<details>
<summary><strong>Validation and testing</strong></summary>

The release workflow passed 24 tests, the image audit and the flasher dry run.

**SHA-256 of `firmware.X1C`**

```text
064e5fee4fa13e05ef5bb3d1ca279986d70b0a717c286fb5f0a9288f046d2e34
```

[Release workflow](https://github.com/kralonur/kws-x1-standalone-rs/actions/runs/48583390804)

</details>

<details>
<summary><strong>Merged pull requests (3)</strong></summary>

| PR | Description |
| --- | --- |
| [#38](https://github.com/kralonur/kws-x1-standalone-rs/pull/38) | Document Linux USB permissions by [@paulcarroty](https://github.com/paulcarroty) |
| [#39](https://github.com/kralonur/kws-x1-standalone-rs/pull/39) | Compress PD logs and add page snapshots |
| [#40](https://github.com/kralonur/kws-x1-standalone-rs/pull/40) | Open exported logs and snapshots in a local web viewer |

</details>

**Full changelog:** [v0.13.1 → v0.14.0](https://github.com/kralonur/kws-x1-standalone-rs/compare/firmware-v0.13.1...firmware-v0.14.0)
