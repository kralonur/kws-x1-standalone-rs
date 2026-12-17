# Charging Log & Snapshot Viewer

[Open the Web Viewer](https://kralonur.github.io/kws-x1-standalone-rs/) · [Project home](../README.md) · [Meter guide](meter-guide.md#charging-logs)

Choose **Try example** on the opening screen to explore a simulated USB PD
charging session without a meter. Under **Snapshots**, click **Inspect** on
**Charger Info** or **Cable Info**, then choose **Full list** to see the
recreated charger scan or the USB4 cable's E-marker details. The sample uses
the current storage format and page code and does not bundle a meter export.

## Open a recording or snapshot

Already have `STORAGE.BIN` or a CSV from the meter? Skip to step 4.

1. **Record or take a snapshot.** Hold **Left + Right** for half a second to
   start a recording (`REC` appears). To save the current page instead, hold
   **OK + Right** for half a second and wait for `SNAPSHOT SAVED` (requires
   firmware v0.14.0 or newer). Snapshots do not require recording.
2. **Connect for export.** If recording, stop it with **Left + Right** and
   wait for `REC` to disappear. Unplug the meter, disconnect its output, and
   set the slider to **OFF/PASS**. Hold **Left + Right** while plugging it
   into your computer with a data-capable USB cable.
3. **Copy the file.** Open the **CHARGE LOG** drive and copy **`STORAGE.BIN`**
   to your computer. It contains both the logs and the snapshots. If you plan
   to clear logs or update firmware, back up every file on the drive. Eject the
   drive before unplugging the meter.
4. **Open the viewer.** Go to the [hosted viewer](https://kralonur.github.io/kws-x1-standalone-rs/)
   in a current browser. Click **Open STORAGE.BIN** or drag your copy of the
   file onto the page. To inspect just one log, open a `VI*.CSV` or `PD*.CSV`
   from the meter instead.

No installation or account is needed for the hosted viewer. GitHub Pages
serves the app; WebAssembly processes the files in your browser. Your files
are not uploaded. The viewer **does not flash or control the meter** and does
not show live readings. You can also [run the same app locally](#run-locally)
without using GitHub Pages.

## What you can view and save

| Tab | What it shows |
| --- | --- |
| **Snapshots** | Open a snapshot with **Inspect** to view its image and text and download WebP, PNG, or TXT. Some Info pages have a **Full** list view. Graph and Ripple snapshots contain text and readings, not the original traces. |
| **Charging Logs** | Pick a session to see a voltage/current chart and, if present, decoded USB PD traffic. **Download CSV** saves the selected stream. PD traffic is recorded only in passthrough, and routine packets are intentionally omitted. |
| **Storage** | Shows sector usage and the contents of `STATUS.TXT`. This tab and **Snapshots** require `STORAGE.BIN`; opening a standalone CSV shows just that log. |

In PD logs, **PD 3.x** describes the message header, not the exact minor
revision. A captured Revision message gives both revision and version, such
as **R3.3 V1.0**. Alert summaries list simultaneous events, including updates
to power, information, revision and discovery. **VCONN powered** comes from
a partner Status message, not a cable Status message.

**Export all (.zip)** saves the session CSVs, `STATUS.TXT`, and every readable
snapshot as WebP and TXT, including full-list WebPs when available. It ignores
view filters and does **not** include the original `STORAGE.BIN`; keep that file
separately. If you opened a single CSV, the ZIP contains only that CSV.

## If something is missing

- **No CHARGE LOG drive:** Use a data-capable cable and a computer USB port.
  Unplug the meter, disconnect its output, set **OFF/PASS**, then reconnect
  while holding **Left + Right**, not **Back + OK** (bootloader). Check that
  **Info → System** shows firmware with Charging Logs support; published
  firmware includes it starting with v0.13.0.
- **No snapshots:** Open `STORAGE.BIN`, not a CSV. Check that you saw
  `SNAPSHOT SAVED` and copied the file after saving the snapshot.
- **No PD log:** Check that the session was recorded in passthrough and had
  PD traffic. A voltage/current-only session is normal in trigger mode.
- **Notice or Damaged / Unsupported:** The viewer follows the current format
  (v0.14.0 introduced compressed PD logs and snapshots). Older and
  newer formats are not guaranteed to work. An intact snapshot from a
  different firmware version may open with a layout warning. Damaged or
  unsupported snapshots are skipped in ZIP exports. For older logs, save the
  original CSVs from the firmware that recorded them before updating. For a
  matching snapshot redraw, use the [command-line renderer](meter-guide.md#page-snapshots)
  from the trusted firmware commit saved in the snapshot.
- **WebAssembly fails to load:** Try reloading in a current browser. If you
  built the app yourself, open the local server URL rather than double-clicking
  `index.html`.

## Run locally

Install [Git](https://git-scm.com/install), [current stable Rust with rustup](https://rustup.rs/),
[Node.js 24](https://nodejs.org/), and the [pnpm](https://pnpm.io/installation)
version listed under `packageManager` in [`web/package.json`](../web/package.json).
No embedded Rust target or flasher is needed for the viewer.

Open a terminal and run:

```sh
git clone https://github.com/kralonur/kws-x1-standalone-rs.git
cd kws-x1-standalone-rs
rustup target add wasm32-unknown-unknown
```

Install `wasm-bindgen-cli` at the **exact** `wasm-bindgen` version in
[`Cargo.lock`](../Cargo.lock) from your checkout. For example, for `0.2.130`:

```sh
cargo install wasm-bindgen-cli --version 0.2.130 --locked
wasm-bindgen --version
```

If the build reports a `wasm-bindgen` version mismatch, install the version
matching your checkout and check that it is first on your `PATH`.

```sh
cd web
pnpm install --frozen-lockfile
pnpm run build
pnpm run preview
```

Open the URL printed in the terminal (usually `http://localhost:4173/`). Keep
that terminal open while you use the viewer; stop it with **Ctrl+C**. Once
built, the local preview and file processing need no internet connection. The
static site is in `web/dist`; you can also serve that folder with another HTTP
server. Opening `web/dist/index.html` as a `file://` URL is not supported.
