# Development

[Project home](../README.md) · [Flashing](flashing.md#flashing) · [Safety contract](SAFETY.md)

- [Build and validation](#build-and-validation)
- [Develop the web viewer](#develop-the-web-viewer)
- [Release automation](#release-automation)
- [Hand-test checklist](#hand-test-checklist)
- [Layout](#layout) and [related repositories](#related-repositories)
- [Hardware reference documents](../README.md#hardware-reference-documents)

## Build and validation

Use the current stable Rust toolchain:

```sh
rustup target add thumbv7em-none-eabihf
cargo fw --locked
```

The ELF is `target/thumbv7em-none-eabihf/release/firmware`.

```sh
cargo fmt --all -- --check
cargo check --locked --workspace --exclude firmware
cargo check --locked -p firmware --target thumbv7em-none-eabihf
cargo clippy --locked --workspace --exclude firmware --all-targets -- -D warnings
KWS_INSTALLER_MANUFACTURER=ci-only.invalid \
  cargo clippy --locked -p firmware --all-features --target thumbv7em-none-eabihf -- -D warnings
cargo test --locked -p firmware-image --lib
cargo test --locked -p firmware-pack --test cli
cargo test --locked -p fusb302-session --lib --tests
cargo test --locked -p firmware-core --lib --tests
cargo test --locked -p meter-ui --lib
cargo test --locked -p log-viewer --lib --example screens
```

Run the host test commands without an embedded `--target`.
The libraries set `test = false`, so their unit tests need the explicit
`--lib`, and `--tests` picks up every integration test in `firmware-core`. See
the [screen gallery](meter-guide.md#screens) for the regeneration command.

The CLI regressions exercise standalone container generation and audit refusal paths
with synthetic files. They never discover or open a device.

Diagnostic features are opt-in: `pd-hold-diagnostic` holds Rd without a sink
session; `pd-boot-diagnostic` boots on the PD page and records progress;
`cable-log` records cable inspection/fatal events; `flash-probe` adds
read-only flash sections to the System page; `i2c-rx-poll-diagnostic`
enables the HAL's receive diagnostic. Flash logging writes persistent storage,
so diagnostic images are not interchangeable with the normal build.

### Package and audit offline

Uses current stable Rust. `cargo fw` builds two programs: the `firmware` and
the `unpacker`. `firmware-pack` packs them into one release image: the unpacker,
followed by the upper-flash code and the main firmware, both compressed
with LZMA2. No baseline image, template file or download is required. `pack`
refuses existing outputs rather than overwriting them; `audit` checks an exact
hash-confirmed image against the supplied builds. Both emit JSON reports to
stdout and never access USB hardware.

Build the packer and both unpackers from the same revision. Before LZMA2,
the packer normalizes Thumb BL and B.W offsets within each erase sector.
The unpacker reverses this before checking the original bytes. Its unfilled
record identifies the filter, so mixing it with the earlier BL-only tools
fails at pack time. Already packed images include their own decoder.

For the optional two-stage fallback below, export `KWS_INSTALLER_MANUFACTURER`
with a domain you own or an email address you control. Build both the USB
unpacker and flasher with that value. For a standalone-only build, skip the
USB unpacker build and omit `--usb-unpacker "$USB"` from both commands.

```sh
cargo fw --locked
cargo build --release -p firmware --bin unpacker --target thumbv7em-none-eabihf \
  --target-dir target/usb --features usb-install --locked
mkdir -p build
ELF=target/thumbv7em-none-eabihf/release
USB=target/usb/thumbv7em-none-eabihf/release/unpacker
cargo run --release -p firmware-pack --locked -- pack \
  --firmware "$ELF/firmware" --unpacker "$ELF/unpacker" --usb-unpacker "$USB" \
  --out build/firmware.X1C > build/package.json
IMAGE_SHA256=$(sha256sum build/firmware.X1C | cut -d ' ' -f 1)
cargo run --release -p firmware-pack --locked -- audit \
  --image build/firmware.X1C --confirm-sha256 "$IMAGE_SHA256" \
  --firmware "$ELF/firmware" --unpacker "$ELF/unpacker" --usb-unpacker "$USB" > build/audit.json
cargo run --release -p flasher --locked -- \
  --dry-run --image build/firmware.X1C --confirm-sha256 "$IMAGE_SHA256"
```

The bootloader only writes the 26 sectors from `0x10000` up to `0x44000`.
For a standalone image, the unpacker runs from RAM on first boot: it checks
both streams' lengths and hashes, writes the PD code to upper flash, then
writes the main firmware over itself and resets into it. Sectors that already
hold the right bytes are skipped. `pack` replays unpacking to verify that the
unpacker never erases unread stream bytes. Its report's `unused_content_bytes`
is the space left in the container, and `release` breaks down sizes by region.

If the standalone image won't fit and a USB unpacker is supplied, the packer
appends the upper region for the flasher to send over USB after the bootloader
step. The unpacker verifies that region before writing the main firmware. The
format is selected at packaging time. Both formats use the same
[flashing command](flashing.md#validate-query-and-flash).

<details>
<summary>Force a two-stage build for local testing</summary>

Use the commands above, replacing `--unpacker "$ELF/unpacker" --usb-unpacker "$USB"`
with `--unpacker "$USB" --usb-install` in both `pack` and `audit`. For hardware
validation, build both the USB unpacker and flasher with your own
`KWS_INSTALLER_MANUFACTURER`. Do not redistribute these test builds.

On one meter under Linux, a two-stage build with a private test ID completed
in one flasher run and booted. A separate test paused after erasing the first
application sector, before programming it. After a power cut at that point,
the factory bootloader accepted a known-good standalone image, which booted
into the Overview screen.

</details>

The standalone container uses the layout implemented by `firmware-image::build_container`:
the two-byte prefix, application bytes, zero fill, a 16-byte descriptor at
payload offset `0x333fc`, a big-endian additive checksum at `0x3340c`, the
`0x80` marker and 559 zero trailer bytes. The complete file is 210498 bytes
(210496-byte payload, 3289 chunks, 26 sectors). The audit verifies its exact hash,
application bytes and vectors, container structure, checksum, trailer and erase
envelope. The application
must fit in 209916 bytes (`0x333fc`); the linker and packager protect the
reserved descriptor and refuse oversized builds.

The generated container passed all 26 batch checks and final bootloader
verification on Linux. The flasher waits for flash programming to settle before
verification and checks response packet checksums. Final verification has
failed intermittently (code 4) after every batch was accepted, so the flasher
then erases and writes the same image once more. If that also fails, stop and
follow the [flashing error guidance](flashing.md#recover-from-an-interrupted-update).
An offline audit is not runtime or safety qualification; neither an audit nor
a matching hash authorizes flashing.

### Build the flasher from source

If you prefer a local build, install current stable Rust and run:

```sh
cargo build --release -p flasher --locked
```

The native executable is `target/release/flasher` or `target/release/flasher.exe`;
use that path in the [flashing commands](flashing.md#validate-query-and-flash).
Native Windows MSVC builds need the C++ Build Tools; macOS builds need Xcode
Command Line Tools.
Linux uses native hidraw without libusb/libudev development packages. Windows
and macOS statically compile HIDAPI's bundled C backend.

To cross-compile the x64 Windows executable on Linux, install
[Zig](https://ziglang.org/learn/getting-started/) and
[cargo-zigbuild](https://github.com/rust-cross/cargo-zigbuild), then run:

```sh
rustup target add x86_64-pc-windows-gnu
cargo zigbuild --release -p flasher --target x86_64-pc-windows-gnu --locked
```

The executable is `target/x86_64-pc-windows-gnu/release/flasher.exe`; copy it and
the exact confirmed firmware container to Windows. No Rust installation or
separate HIDAPI DLL is required on the destination. The shared `firmware-image`
crate keeps the host flasher independent of the embedded runtime dependencies.

## Develop the web viewer

Follow [Run locally](web-viewer.md#run-locally) for Node, pnpm, and the
matching `wasm-bindgen` CLI. Run these commands from `web/` once dependencies
are installed:

```sh
pnpm run build:wasm
pnpm run build:example
pnpm run dev
```

Open the URL Vite prints. Frontend edits reload automatically. Rerun both
build commands after changing the Rust log format or page renderer; `dev`
starts Vite but does not regenerate assets.

To change **Try example**, edit
[`example-storage.json`](../log-viewer/examples/screens/example-storage.json)
and rerun `pnpm run build:example` from `web/`. No Rust edits are needed for
new values. `session` holds chart samples as `[mV, mA]` pairs, a zero-based
snapshot sample index, a one-based request PDO position, and packet times in
milliseconds (Source Capabilities, Request, Accept, PS_RDY). `charger` holds
PDO ratings in mV/mA, probe findings, and the USB PD extended capabilities
and status payload bytes. `cable` holds the Discover Identity and Discover
SVIDs replies as hex VDOs (including the message headers), plus only the
manufacturer VID/PID bytes.

The `screens example-storage <file>` command writes the journal in the
current format and renders the snapshots. Production builds regenerate it
automatically. Never bundle a raw meter export. Before submitting changes, run:

```sh
pnpm run build
pnpm run format:check
pnpm run lint
pnpm run check
```

The viewer uses the same log definitions and snapshot renderer as the native
`log-viewer` tool. Sector and record tags identify the storage formats. The
firmware version and build commit carried by each snapshot are provenance for
redraws, not a substitute for a format tag; a `STORAGE.BIN` can contain
snapshots made by different builds. When changing an on-disk format, update
its reader in the same change, give incompatible records a distinguishable
format, and document what users need to export before updating. The viewer
never fetches or runs renderer code named by a snapshot.

## Release automation

### Preparing release notes

Commit [`release-notes/<tag>.md`](../release-notes/) in the version PR. Use the
full tag for the product being released, including any prerelease suffix:

| Version source | Example notes file |
| --- | --- |
| `firmware/Cargo.toml` | `release-notes/firmware-v0.17.0.md` |
| `flasher/Cargo.toml` | `release-notes/flasher-v0.4.0.md` |

Describe the changes for users. Credit external fixes, reports, suggestions
and testing with `@username` beside the relevant change and link the evidence.
Leave downloads and checksums in Assets. Only report tests already completed.
Compare against the previous release of the same product. Distinguish offline
checks from hardware testing.

The [notes check](../.github/workflows/check-release-notes.yml) runs on release
PRs and again on the tag. Notes must be nonblank, under 10,000 characters and
free of template placeholders. End with a full changelog link to the exact
tag (full history for a first release). The publisher uses the tag as the title
and the validated Markdown from that commit as the body. Missing or invalid
notes block publication. There is no generated fallback.

PRs check both manifest versions; a tag selects only its own product.
A suffix such as `-test.1` marks either product as a prerelease, never Latest.

### Correcting published release notes

To correct a published description, edit [`release-notes/<tag>.md`](../release-notes/)
in a pull request. Use the exact tag, including any prerelease suffix. On a push
to `main`, the [sync workflow](../.github/workflows/release-notes.yml) updates
only the body of the matching published release. It never changes tags or assets.
Adding, renaming or deleting a file does not publish, update or remove a release.

Keep the notes nonempty and under 10,000 characters. If someone edited the
description directly on GitHub, first bring the file in line with the live
text in a separate merge. Then submit the correction.

### Firmware builds and release downloads

`.github/workflows/firmware.yml` runs on pull requests, pushes to `main` (except
release-note-only changes), manual runs and **`firmware-v*` tags**, independently
of flasher releases. It checks
formatting, firmware Clippy (including diagnostics), and the offline packaging
regressions, then builds release firmware **without diagnostic features**
for `thumbv7em-none-eabihf`.

Every run packs the release `.X1C` from those builds, runs the offline image audit,
and validates it with the Rust flasher's `--dry-run`. CI never opens USB hardware
or flashes a device. Invalid applications, containers or failed audits block
publication. Generated release files live in the ignored `dist/` directory.

The `firmware` CI artifact contains the image, checksums, and packaging/audit
reports. Before tagging a two-stage release, test the candidate image on the
meter with the published flasher, check that it boots normally, and set the
`KWS_APPROVED_TWO_STAGE_SHA256` GitHub Actions repository variable to that image's
lowercase SHA-256. Publication fails if the tagged build differs from the
tested image. Pushing an unused `firmware-v` tag publishes an eligible build
as a [GitHub Release](https://github.com/kralonur/kws-x1-standalone-rs/releases)
after the checks pass. Commit and push the source first. Set `tag` to
`firmware-v` followed by the version in `firmware/Cargo.toml`, then run:

```sh
git tag "$tag"
git push origin "$tag"
```

Downloads contain `firmware.X1C`, `SHA256SUMS` and the project licenses.
Packaging and audit JSON reports stay in CI artifacts. They are not release
downloads and are not needed to flash.
See [Validate, query and flash](flashing.md#validate-query-and-flash) for checking
release downloads and using the lowercase image hash. A CI audit is structural
validation, **not hardware or safety qualification**.

Publishing a release does not authorize device I/O or establish runtime safety.
Before flashing, approve the exact `.X1C` and SHA-256, follow the flashing checks,
and verify final bootloader acceptance and successful boot. Build reports are
for offline diagnostics; users only need the image, its checksum and the flasher.

Only the publishing job has release-write permission; actions are pinned to
full commit hashes. Firmware tags do not trigger the flasher workflow, and
flasher tags do not trigger the firmware workflow.

### Flasher builds and release downloads

`.github/workflows/flasher.yml` validates pull requests and pushes to `main`
that touch `flasher/`, `firmware-image/` or the workflow itself. It also runs
on `flasher-v*` tags and can be run manually after dependency-only changes.
Offline tests check image validation, installer selection and transfer. The
workflow builds the flasher natively on
Linux, Windows and both macOS architectures, runs `--help` without hardware
access, and packages the executable, README and licenses. Firmware images are
not included.

Regular CI and manually dispatched runs provide downloadable build artifacts.
Pushing a `flasher-v` version tag publishes [GitHub Release downloads](https://github.com/kralonur/kws-x1-standalone-rs/releases)
only after validation and every package job succeed. Flasher releases are
independently versioned; `firmware-v*` tags do not trigger this workflow.
Each [platform archive](flashing.md#download-and-prerequisites) gets a `.sha256`
checksum file.

Set the `KWS_INSTALLER_MANUFACTURER` GitHub Actions repository variable before
publishing a flasher release. CI compiles this same value into the flasher and
the USB unpacker. After committing and pushing the release source, set `tag`
to `flasher-v` followed by an unused version matching `flasher/Cargo.toml`, then
run `git tag "$tag"` and `git push origin "$tag"`.

Only the final publishing job receives release-write permission. The actions
are pinned to full commit hashes. Binaries are not certificate-signed or Apple
notarized; packaging does not replace hardware validation.

### Web viewer deployment

[`.github/workflows/deploy-pages.yml`](../.github/workflows/deploy-pages.yml)
builds the viewer on pushes to `main` (except release-note-only changes) or
runs started manually. It uses the `wasm-bindgen` version in `Cargo.lock` and
the pnpm version in `web/package.json`.
After the build, format, lint and type checks pass, it publishes `web/dist` to
[GitHub Pages](https://kralonur.github.io/kws-x1-standalone-rs/). In the repo's
Pages settings, the source is **GitHub Actions**. No firmware tag is required;
the hosted viewer follows `main`, not the latest firmware release tag.

## Hand-test checklist

There is no hardware test rig, so run this list on the meter after every flash
that touches the behaviour in a step. Leave the output unloaded, or use a load
rated for the selected voltage. Any `ERR:` code, unexpected restart or frozen
screen fails the run: note the code and the System page `LAST RESET:` first.

Before flashing:

1. The [build](#build-and-validation) checks and host tests pass, the image passes the offline
   audit, and `flasher --dry-run` accepts it.

Passthrough (slider at passthrough, then power up):

2. The overview measures. Nothing negotiates, and the charger powers the far
   side as if the meter were a plain cable.

Sink (slider at sink, then power up from a PD charger through a cable):

3. The overview shows voltage, current and the flow chevrons. Tilt the meter:
   with rotation on auto, the screen follows, and Left and Right swap with
   it. On the overview, hold OK: `MAX` resets once the card has filled.
   OK, Right: the lines page updates
   D+, D-, CC1 and CC2, and the CC pin the overview names reads above 0 V.
   Compare the values with a multimeter where the lines are reachable.
   Right: Energy counts up under load. Right: Graph plots the last minutes;
   OK and Left/Right switch the trace and window.
4. Settings (Back on Overview): brightness, rotation, energy memory, timer
   calibration and Charging Logs are available.
   `TIMER: ELAPSED` counts even without a load; `ACTIVE` pauses without a
   load and advances with a steady load above 0.2 W. Switching modes keeps
   the accumulated time. Change brightness, rotation and timer mode, then
   unplug and plug in again: all three are kept. With energy memory on,
   wait for a checkpoint before unplugging; the saved totals and time return.
   On a meter with a full legacy settings sector and a stale SCP request,
   check that it starts in normal PD mode. Compare Flash Storage snapshots
   from the USB log export before and after: a second `4B575354` sector should
   have room, even if the count of completely blank sectors is still zero.
   Check calibration and existing logs, then enter SCP, let detection finish
   and reconnect. It should start normally again.
5. PD Profiles page (Trigger group, OK to reach its tabs): step through the
   profiles, confirm one, check the overview voltage, then go back to 5 V.
6. PPS page (PPS charger): step voltage and current, confirm, check the
   overview. AVS page (SPR AVS charger): step the voltage, confirm, check the
   overview.
   Charger page with a PD power bank: the `BATTERY` section lists its charge.
7. Charger page (Info group): it lists the offer. With an EPR charger the
   28 V and higher objects appear by themselves. With a 3 A cable, objects
   that need 5 A carry `*`. With a real EPR cable, request 28 V or an EPR AVS
   voltage: the hint row shows `EPR: entering mode`, then the overview reads
   the voltage and the charger page counts `KEEP:` up. Requesting an SPR
   profile returns to SPR; so does holding Back, which then stops at 5 V. With the meter's plug straight in the
   charger, the profile and AVS pages leave EPR out.
8. Cable page with an e-marked cable, from 9 V or higher: hold OK drops to 5 V
   and it shows the marker's details.
9. System page: serial number, firmware version and meter temperature appear
   first. Scroll to check that `LAST RESET:` reads `POWER` after a plain
   plug-in and the I2C fault counters stay at zero. The experimental
   temperature needs comparison with an independent temperature reference
   and must rise as the meter warms; a plausible number alone does not
   establish sensor validity. Compare line/ripple readings and Quick Charge
   operation before and after visiting System.
10. Unplug and plug the charger back in mid-session: the meter boots and
    negotiates again.
11. A port without PD (computer USB-A, or Type-C without PD): the PD page
    reports no capabilities, the overview keeps measuring with its heartbeat
    dot not red, and the System page reads `I2C FAULT  OK`.

5 A cable test (meter plugged straight into the charger, no cable):

12. On the charger page, hold OK. The screen blacks out once, then the charger
    page shows `POWER` in its heading and lists the 5 A objects.
13. Left, Right and the other tabs and groups do nothing. Hold OK: the EPR list is asked
    for again.
14. Back: one more restart, into normal mode. The 5 A objects carry `*` again,
    and the cable page reads `NOT ACTING AS 5A CABLE`.
15. If a test boot ever shows `5A TEST DID NOT START`, record its heading. Then
    holding OK must try once more and not loop.

Charging Logs (with the output disconnected):

- Boot normally and verify **Overview** appears. Start a short recording in
  **Settings → Charging Logs** and check `REC`. Reboot normally and check
  that `REC` returns. Stop recording and reboot again; `REC` should stay off.
- With the output disconnected, save an Overview snapshot and an Info-page
  snapshot with **OK + Right**. Wait for `SNAPSHOT SAVED` each time.
- Boot in **OFF/PASS** while holding **Left + Right**. Verify that **CHARGE LOG**
  mounts read-only. Copy `STORAGE.BIN` and the CSVs, then eject it before unplugging.
- Open the copy in the [viewer](web-viewer.md). Check that the voltage/current
  table has samples from separate sessions, the Info snapshot offers a full
  list, and **Export all (.zip)** includes the same session CSVs as the drive.
  To check decoded PD traffic, use a passthrough session recorded with a PD load.

## Safety

See [the safety contract](SAFETY.md) before changing PD handling or preparing
an image. Compilation is not hardware or USB-IF qualification. The firmware runs
on the meter and some features have been checked by hand, but there is no
systematic hardware regression suite. The experimental meter-temperature
input and accuracy remain unverified. Packaging must independently
preserve the bootloader and settings regions; passing the offline
audit and dry-run still does not authorize flashing. Runtime architecture cleanup
and hardware qualification remain separate from this port.

## Layout

Rust 2024 firmware using Embassy on HC32. The application and FUSB302 adapter
are local; the HAL, PAC, controller crates, PD policy and PD engine are pinned Git
dependencies. No external source snapshots are maintained here.

The PD engine is `pd-sink`; `fusb302-session` gives it the FUSB302 as its `pd-phy`
radio, and `firmware_core::pd_spr` is its policy. The local `fusb302-session` package retains the
`fusb302_pd` library name. It uses `fusb302-driver` for snapshots, power,
SOP filters, retries, CC routing, gated TX, BIST, resets and individual
read-clear interrupts. The session retains switch write ordering and exact
readback, including the flush that clears cable filters. The external
`fusb302-pd` (aliased as `fusb302-wire`) provides completed FIFO reads,
live line arbitration, cable route validation and TX confirmation.
Pin both controller crates to the same full Git revision in `Cargo.toml`.
The session remains the sole interrupt owner. It supplies independent voltage
supervision, the board-specific Rp exception, cable policy and reset sequencing.
Do not run a second transport on the same FIFO.

- `firmware/`: startup, peripheral ownership, async tasks, meter/UI and PD routing.
- `firmware-core/`: board limits, buttons and navigation, panel geometry,
  settings records, and the energy totals and graph history.
- `firmware-image/`: shared container layout, builder, checksum validation and
  the self-unpacking release format.
- `firmware-pack/`: host-only Rust release packing and auditing.
- `flasher/`: host-only Rust USB flashing.
- `fusb302-pd/`: checked controller configuration, FIFO transport, gated sink
  sessions and receive-only passthrough.
- `log-viewer/`: shared host/WASM library for parsing `STORAGE.BIN`, decoding
  USB PD logs, and redrawing page snapshots (`examples/screens.rs` CLI).
- `web-wasm/`: thin `wasm-bindgen` wrapper over `log-viewer` for the browser.
- `web/`: static Svelte 5 + Tailwind CSS v4 + TypeScript viewer for
  `STORAGE.BIN` and exported CSV logs (runs 100% locally in the browser).

The firmware starts at the existing bootloader's application entry. The PD
stack runs from upper flash, starting at `0x44000` and ending before
`0x64000` with Charging Logs or `0x6c000` without. The bootloader never writes
this area; the unpacker fills it on first boot (see
[Package and audit offline](#package-and-audit-offline)). It does not use the
original graphics bank and may grow into it; "standalone" does not mean
a replacement bootloader or a self-contained whole-flash image. Legacy hybrid overlays, offline firmware
experiments and historical test suites are not included. `firmware-pack` reuses
the shared `firmware-image` builder for standalone generation and offline auditing;
`flasher` provides guarded USB flashing without imposing the project's vector
policy on stock/custom firmware.

## Related repositories

These repositories form one firmware project. The firmware pins each library
by full Git revision, and every library is usable on its own.

| Repository | Contents |
| ---------- | -------- |
| [kws-x1-standalone-rs](https://github.com/kralonur/kws-x1-standalone-rs) | firmware for a USB-C power meter, built on the libraries below |
| [hc32f460-rs](https://github.com/kralonur/hc32f460-rs) | `hc32f460-pac` and `hc32f460-hal`: peripheral access crate and Embassy HAL for the HC32F460 MCU |
| [fusb302-rs](https://github.com/kralonur/fusb302-rs) | `fusb302-driver` and `fusb302-pd`: asynchronous controller access and USB PD transport |
| [embedded-charging-protocols-rs](https://github.com/kralonur/embedded-charging-protocols-rs) | `pd-inspect`, `qc-protocol` and `single-wire-protocols`: allocation-free, `no_std`, hardware-independent USB PD inspection, Quick Charge, and SCP, FCP and Samsung AFC |
| [pd-stack-rs](https://github.com/kralonur/pd-stack-rs) | `pd-message`, `pd-phy`, `pd-protocol`, `pd-sink`, `pd-source` and `pd-drp`: USB PD messages, the PHY interface, and the sink, source and dual-role engines |

### Adapting it to other hardware

- **Another HC32F460 board:** use `hc32f460-rs` as it is, and take pin
  setup, clocks and the task layout from `firmware/src/main.rs`.
- **Another MCU with a FUSB302:** `fusb302-session` uses the controller crates above,
  `embedded-hal-async` I2C and `pd-phy`. Describe your board in `port::Board`
  (power-on register baseline, CC threshold, cable inspection) and implement the
  gated bus.
- **Another PD controller:** implement `pd-phy` for it and run `pd-sink`.
- **Board-specific and not portable as is:** the panel setup, the flash
  layout, the bootloader image format and the `firmware-pack` validation policy.
