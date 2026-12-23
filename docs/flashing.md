# Flashing

[Project home](../README.md) · [Meter guide](meter-guide.md) · [Build from source](development.md#build-the-flasher-from-source)

**Bootloader mode:** hold **Back** and **OK** together while plugging the
meter into the computer. The meter then starts in its bootloader, ready to be
flashed, instead of the firmware.

Use the project's flasher **v0.3.1 or newer** for **two-stage firmware
releases**, introduced in v0.13.0. One command handles both stages without a
manual reconnect or a manufacturer flag. Keep USB connected until **Overview**
appears.

**Before updating, back up your session.** In [CSV Lite](meter-guide.md#csv-lite)
copy MEDIDAS.CSV. In the full build [copy the CHARGE LOG drive](meter-guide.md#export-to-a-computer).
If you're upgrading from v0.13.x or earlier, the update can overwrite part of
the old log area. [The PD log format changed in v0.14.0](meter-guide.md#upgrading-from-older-firmware).
The [Web Viewer](web-viewer.md) opens `STORAGE.BIN` and CSV exports; it does
not install firmware. The flasher opens `firmware.X1C`, not `STORAGE.BIN`.

## Download and prerequisites

Download the archive and its `.sha256` file from a **`flasher-v*` release** under
[GitHub Releases](https://github.com/kralonur/kws-x1-standalone-rs/releases).
Flasher releases are separate from firmware releases. Choose the archive for
your OS and CPU:

- Linux x64: `flasher-x86_64-unknown-linux-gnu.tar.gz` (glibc-based Linux; built on Ubuntu 22.04).
- Windows x64: `flasher-x86_64-pc-windows-msvc.zip` (Windows 10/11).
- macOS Intel: `flasher-x86_64-apple-darwin.tar.gz`.
- macOS Apple Silicon: `flasher-aarch64-apple-darwin.tar.gz`.

Verify the archive before extracting it. Use `sha256sum --check flasher-<target>.sha256`
on Linux or `shasum -a 256 --check flasher-<target>.sha256` on macOS, replacing
`<target>` with the target in the actual checksum filename. On Windows compare
`Get-FileHash .\flasher-x86_64-pc-windows-msvc.zip -Algorithm SHA256` with the hash
in `flasher-x86_64-pc-windows-msvc.sha256`.

From the **`firmware-v*`** release, download both `firmware.X1C` and
`SHA256SUMS`. The flasher and firmware are separate downloads.

You need:

- The extracted `flasher` or `flasher.exe` and an independently approved `.X1C`
  firmware container with its exact lowercase SHA-256. Flasher archives contain
  **no firmware images**; raw `.bin` files are not accepted.
- A data-capable USB connection; flashing requires the device in **Bootloader**
  mode. Leave the output unloaded during the update.
- On Linux, permission to access the HID device. If opening it is denied, use
  `sudo` for the device-access command or configure a hidraw udev permission rule
  for bootloader USB ID `1105:000a` and, for a two-stage update, the temporary
  USB installer `16c0:05df`:
  ```bash
  printf '%s\n' \
    'KERNEL=="hidraw*", SUBSYSTEM=="hidraw", ATTRS{idVendor}=="1105", ATTRS{idProduct}=="000a", MODE="0660", TAG+="uaccess"' \
    'KERNEL=="hidraw*", SUBSYSTEM=="hidraw", ATTRS{idVendor}=="16c0", ATTRS{idProduct}=="05df", MODE="0660", TAG+="uaccess"' \
    | sudo tee /etc/udev/rules.d/51-kws-x1.rules
  sudo udevadm control --reload-rules && sudo udevadm trigger --subsystem-match=hidraw
  ```
  Replug the device if it was already connected. An offline dry-run needs no USB permissions.
- On Windows, the built-in HID driver; do not replace it with a libusb driver.

The downloaded binary needs **no Rust installation**, build tools or separate
HIDAPI DLL. Building and packaging from source uses Rust tooling, not a scripting
runtime. Release binaries are not certificate-signed or Apple-notarized; follow
your OS's security policy when running downloaded code.

## Validate, query and flash

Open a terminal in the directory containing the extracted executable and your
firmware. Replace `<approved-sha256>` with the independently approved image hash,
not merely the hash of an arbitrary download. For a project release, compare
the local hash with the `firmware.X1C` entry in the published `SHA256SUMS`.
Use `sha256sum firmware.X1C` on Linux, `shasum -a 256 firmware.X1C` on macOS, or
`Get-FileHash .\firmware.X1C -Algorithm SHA256` in PowerShell. The confirmation
argument must be lowercase.

First validate offline; this does not discover or open hardware:

```sh
# Linux/macOS
./flasher --dry-run --image firmware.X1C --confirm-sha256 "<approved-sha256>"
```

```powershell
# Windows PowerShell
.\flasher.exe --dry-run --image .\firmware.X1C --confirm-sha256 "<approved-sha256>"
```

After connecting in Bootloader mode, an optional mode query is `./flasher --info`
on Linux/macOS or `.\flasher.exe --info` in PowerShell. **This performs device I/O**
and needs separate authorization; mode `0` means bootloader. It cannot be combined with `--dry-run` or image arguments.

**Only after approving the exact image and hash**, flash it:

```sh
# Linux/macOS: this writes the device
./flasher --image firmware.X1C --confirm-sha256 "<approved-sha256>"
```

```powershell
# Windows PowerShell: this writes the device
.\flasher.exe --image .\firmware.X1C --confirm-sha256 "<approved-sha256>"
```

The flasher identifies the image format and shows progress for each stage.
Add `--verbose` (or `-v`) for image details and per-batch USB diagnostics.

For local two-stage builds, compile the flasher with the same installer
identity as the USB unpacker. Connect only one meter. The flasher stops before
writing if it sees both a bootloader and a matching waiting installer. For a
standalone image, if multiple matching HID paths are found, use
`--device "<HIDAPI-path>"` with an exact path shown by the error. `--device`
selects the starting bootloader, not the installer, and disables resuming a
waiting installer.

## What the flasher checks and does

Before USB discovery it checks the exact image hash, container prefix, checksum,
trailer and application erase limits. It keeps those validated bytes in memory.
It accepts stock and custom application layouts, with **no hash deny list or
project-specific vector checks**. Passing validation does not establish that an
image is compatible or safe to run.

After verifying bootloader mode, it erases only the application envelope,
sends 64-byte HID reports in checksum-acknowledged batches, requests final
bootloader verification, and sends reboot **only after final acceptance**.
A partial final report is zero-padded for transport without changing the image
or its checksum. The bootloader stage does not write outside the application
envelope.

If final bootloader verification returns code 4, the tool automatically makes
one more full erase-and-write pass with the same approved image. Other
transport or protocol errors stop immediately. It never restores another image.

**Keep the meter powered until the measurement screen appears.** A blank,
backlit screen is normal while the firmware is being installed. For a two-stage
image, the flasher waits for the temporary installer after reboot and sends
and verifies the remaining data. It skips this transfer if the data is already
installed. **`Transfer complete` does not mean the update is finished:** the
meter is still writing the main firmware and will reboot on its own.

Linux flashing has passed final verification for both the generated project
image and stock firmware; stock boot was confirmed. The x64 Windows GNU
cross-build has also flashed project and stock firmware, and the Windows MSVC
and macOS release builds have flashed the project firmware.
See [the safety contract](SAFETY.md) for the full limits.

## Recover from an interrupted update

- If a two-stage meter is waiting in the installer (blank, backlit screen and
  visible to the PC as the installer), run the same command with the exact same
  image and hash, without `--device`. If reconnecting, don't hold any buttons.
  The flasher refuses to resume with a different build.
- If the backlight blinks, the screen stays dark, or you no longer have the
  exact image needed to resume, reconnect while holding **Back + OK** and flash
  a known-good `.X1C`. The factory bootloader is not overwritten.
- If the command exits with an error before the bootloader accepts the image,
  leave the meter in bootloader mode. It has not been told to reboot. A retry
  or restoration still requires approval of the exact image and hash.

## Going back to stock

[Export your logs and snapshots](meter-guide.md#export-to-a-computer) before downgrading.
The bootloader is never touched, so Back + OK still works after this
firmware has run. The flasher does not erase upper flash when installing a
stock image. Flashing the stock V1.0.5V image was tested on a
real meter: stock booted, and its settings and PD triggering worked normally.
This firmware's saved settings records stay in flash, and stock ran fine with
them there.

Stock images can be found through
[this blog post](https://tomoca2.hatenablog.com/entry/2026/02/15/221952). This
project is not associated with its author, and the images are not distributed
here.

The Rust `flasher` accepts original firmware containers with the same hash,
container and erase-limit checks described above. Use `--dry-run` first; actual
stock flashing succeeded with the x64 Windows GNU cross-build.
The vendor's updater is another option.
