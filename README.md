# Corsair Virtuoso XT Plasma 6 Plasmoid

A lightweight, standalone KDE Plasma 6 battery and charging widget for the **Corsair Virtuoso XT** headset, backed by a minimal Rust `/dev/hidraw` helper with event-driven USB detection.

No Python runtime, no external daemon, and no `hidapi` or `libudev` dependencies—just a single statically linked Rust helper bundled inside a pure-QML Plasma 6 applet.

## Features

- **Near-instant plug/unplug updates:** Sleeps at 0% CPU on Linux `NETLINK_KOBJECT_UEVENT` (`--watch-once`) with a 250 ms debounce, updating the widget as soon as you plug in, unplug, or flip the earcup Wireless/USB switch.
- **Full 3-PID Virtuoso XT support:** Handles 2.4 GHz Slipstream wireless, USB-C charging while in Wireless mode, and wired USB mode natively.
- **Safe, non-intrusive HID queries:** Reads battery and charge state passively over Corsair's 65-byte V2W protocol, serializes concurrent runs with `flock`, and never touches PipeWire/ALSA audio, microphone state, sidetone, or RGB lighting.
- **Native KDE Plasma 6 UI:** Uses Kirigami theme colors (`positive`, `neutral`, `negative`, and `disabled` text accents), symbolic icons, compact horizontal/vertical panel layouts, middle-click refresh, and a configurable fallback poll interval.

## Supported Hardware States (VID `0x1b1c`)

| USB PID | Physical State | How It's Read |
| :--- | :--- | :--- |
| `0x0a64` | 2.4 GHz Wireless Receiver | Queries battery and charge state via `EP_HEADSET` (`0x09`) on HID interface `3` |
| `0x0a63` | USB-C plugged in (switch on **Wireless**) | Flags wired USB charging while `0x0a64` continues reporting live percentage |
| `0x0a62` | USB-C plugged in (switch on **USB**) | Queries battery and charge state directly via `EP_DIRECT` (`0x08`) on HID interface `3` |

## Requirements

- **OS:** Linux with `hidraw` and `systemd-udevd` (`uaccess` ACL support)
- **Desktop:** KDE Plasma 6.0+ (`kpackagetool6`)
- **Build:** Rust toolchain (`cargo`)

## Installation

1. Clone the repository and run the installer with `--install-udev` (grants non-root `uaccess` permissions via `/etc/udev/rules.d/70-corsair-virtuoso-xt.rules`, ordered before systemd's `73-seat-late.rules`):

   ```bash
   git clone [https://github.com/PolygonPrincess/corsair-virtuoso-plasmoid.git](https://github.com/PolygonPrincess/corsair-virtuoso-plasmoid.git)
   cd corsair-virtuoso-plasmoid
   ./scripts/install.sh --install-udev
   ```

2. Add the widget to your panel or desktop:
   - Right-click your panel → **Enter Edit Mode** → **Add Widgets** → search for **Corsair Virtuoso XT**.

### Upgrading

After pulling changes or editing the source:

```bash
./scripts/install.sh
systemctl --user restart plasma-plasmashell.service
```

## Usage & Configuration

- **Left-click:** Opens the battery status popup with connection mode, progress bar, and manual refresh button.
- **Middle-click:** Triggers an immediate one-shot battery refresh from the panel.
- **Right-click → Configure Corsair Virtuoso XT:**
  - **Poll interval:** Fallback refresh interval when idle or charging from an external wall adapter (`10–300 s`, default `30 s`).
  - **Show status text in panel:** Toggle the percentage/status label next to the headset icon.

## Backend CLI & Debugging

The Rust backend is installed at `~/.local/share/plasma/plasmoids/io.local.corsair.virtuoso/contents/bin/corsair-virtuoso-status` and can be run directly for diagnostics:

```bash
# Single JSON status query
corsair-virtuoso-status --json

# Verbose hex TX/RX trace and timing on stderr
corsair-virtuoso-status --debug

# Wait for a Corsair USB/hidraw uevent or fallback interval, then output JSON
corsair-virtuoso-status --json --watch-once --interval 30
```

Available flags:
- `--json` — Print status JSON to `stdout` (default behavior)
- `--debug` — Log discovery, HID hex frames, netlink events, and timings to `stderr`
- `--timeout-ms <ms>` — Per-read HID timeout (`10–2000`, default `160`)
- `--watch-once` — Block on netlink uevents until a device change or `--interval` expires, then query and exit
- `--interval <secs>` — Watch fallback interval (`5–3600`, default `30`)

Example JSON output:

```json
{"state":"discharging","percent":66,"charging":false,"mode":"wireless","wired_usb_present":false}
```

### Running Tests

```bash
cargo test
```

## Uninstall

```bash
kpackagetool6 --type Plasma/Applet --remove io.local.corsair.virtuoso
sudo rm -f /etc/udev/rules.d/70-corsair-virtuoso-xt.rules
sudo udevadm control --reload-rules
```

## License

Licensed under [GPL-2.0-or-later](https://www.gnu.org/licenses/old-licenses/gpl-2.0.html).