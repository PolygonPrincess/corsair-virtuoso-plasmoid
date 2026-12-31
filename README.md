# Corsair Virtuoso XT Plasma 6 Plasmoid

A standalone KDE Plasma 6 battery and charging widget for the **Corsair Virtuoso XT** headset, powered by a minimal Rust `/dev/hidraw` helper bundled directly inside the plasmoid. No Python runtime, background daemon, `hidapi`, or `libudev` required—and it never touches PipeWire/ALSA audio, mic state, sidetone, or RGB lighting.

## Highlights

- **Instant plug/unplug updates:** Sleeps at 0% CPU on Linux `NETLINK_KOBJECT_UEVENT` (`--watch-once`) with a 50 ms remove / 250 ms add debounce, reacting immediately when you plug in, unplug, or flip the earcup Wireless/USB switch.
- **All 3 Virtuoso XT modes:** Supports 2.4 GHz Slipstream wireless, USB-C charging in Wireless mode, and wired USB mode.
- **Safe HID access:** Uses passive 65-byte V2W queries serialized with `flock` across concurrent runs.
- **Native Plasma 6 UI:** Uses Kirigami semantic colors, symbolic icons, horizontal/vertical panel layouts, and optional auto-hide when asleep or disconnected.

## Quick Start

**Requirements:** Linux (`hidraw` + `systemd-udevd` `uaccess`), KDE Plasma 6.0+ (`kpackagetool6`), and Rust (`cargo`).

1. **Build and install** (also installs `/etc/udev/rules.d/70-corsair-virtuoso-xt.rules` ahead of systemd's `73-seat-late.rules` for non-root `uaccess` permissions):

   ```bash
   git clone https://github.com/PolygonPrincess/corsair-virtuoso-plasmoid.git
   cd corsair-virtuoso-plasmoid
   ./scripts/install.sh --install-udev
   ```

2. **Add to Plasma:** Right-click your panel → **Enter Edit Mode** → **Add Widgets** → search for **Corsair Virtuoso XT**.

### Upgrading

```bash
./scripts/install.sh
systemctl --user restart plasma-plasmashell.service
```

## Usage & Settings

- **Left-click:** Opens the popup with connection mode, progress bar, and manual refresh button.
- **Middle-click:** Triggers an immediate battery refresh from the panel.
- **Right-click → Configure Corsair Virtuoso XT:**

| Setting | Default | Description |
| :--- | :--- | :--- |
| **Poll interval** | `10 s` | Fallback refresh interval (`5–300 s`) when idle or charging via an external adapter |
| **Show status text in panel** | Enabled | Shows the percentage/status label next to the headset icon |
| **Hide when asleep or disconnected** | Enabled | Collapses the panel widget when inactive (reappears in Panel Edit Mode) |

## Supported Hardware Modes (VID `0x1b1c`)

| USB PID | Physical State | How It's Read |
| :--- | :--- | :--- |
| `0x0a64` | 2.4 GHz Wireless Receiver | Queries battery & charge via `EP_HEADSET` (`0x09`) on HID interface `3` |
| `0x0a63` | USB-C plugged in (switch on **Wireless**) | Signals wired USB charging while `0x0a64` reports live percentage |
| `0x0a62` | USB-C plugged in (switch on **USB**) | Queries battery & charge directly via `EP_DIRECT` (`0x08`) on HID interface `3` |

## CLI & Debugging

The bundled binary lives at `~/.local/share/plasma/plasmoids/io.local.corsair.virtuoso/contents/bin/corsair-virtuoso-status`:

```bash
corsair-virtuoso-status --json
corsair-virtuoso-status --debug
corsair-virtuoso-status --json --watch-once --interval 10
```

| Flag | Description |
| :--- | :--- |
| `--json` | Print single-line status JSON to `stdout` (default) |
| `--debug` | Log discovery, HID hex frames, netlink events, and timings to `stderr` |
| `--timeout-ms <ms>` | Per-read HID timeout (`10–2000`, default `160`) |
| `--watch-once` | Wait for a matching netlink uevent or `--interval` timeout, then query and exit |
| `--interval <secs>` | Watch fallback interval (`5–3600`, default `30`) |

Example output:

```json
{"state":"discharging","percent":66,"charging":false,"mode":"wireless","wired_usb_present":false}
```

Run the Rust unit tests with:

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
