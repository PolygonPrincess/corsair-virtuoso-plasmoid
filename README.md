# Corsair Virtuoso XT Widget for KDE Plasma 6

A lightweight KDE Plasma 6 panel widget that displays battery level, charging status, and connection mode for the **Corsair Virtuoso XT** headset.

It bundles a small, self-contained Rust helper right inside the widget—so there is no background daemon to manage, no Python environment to set up, and no extra libraries to install. It only reads battery and charging status and never touches your audio, microphone, sidetone, or RGB lighting.

## Features

- **Instant updates, zero idle CPU:** Reacts immediately when you plug in the receiver, connect a USB-C cable, or flip the Wireless/USB switch on the headset, while sleeping quietly the rest of the time.
- **Works in every mode:** Supports 2.4 GHz wireless, wireless with a USB-C charging cable plugged in, and wired USB mode.
- **Clean Plasma 6 integration:** Adapts to your KDE color scheme, works on both horizontal and vertical panels, and can automatically hide itself when the headset is asleep or unplugged.
- **Clear status indicators:** Uses theme icons to show whether you are charging wirelessly or running in wired USB mode, alongside a full battery popup on click.

## Installation (Pre-Built Release)

Most users don't need to install Rust or compile anything. Pre-built packages are provided for **64-bit Intel/AMD (`x86_64`) Linux**; if you're on another architecture, see [Building from Source](#building-from-source) below.

**Requirements:** `x86_64` Linux with `systemd-udevd` and KDE Plasma 6.0+.

### 1. Download the widget
Go to the [**Releases**](https://github.com/PolygonPrincess/corsair-virtuoso-plasmoid/releases) page and download the latest `corsair-virtuoso-xt-*-x86_64.plasmoid` file.

### 2. Install the `.plasmoid` file
Install it from a terminal:

```bash
kpackagetool6 --type Plasma/Applet --install corsair-virtuoso-xt-*-x86_64.plasmoid
```

*(Prefer a GUI? Right-click your panel → **Enter Edit Mode** → **Add Widgets** → **Get New…** → **Install Widget From Local File…** and pick the downloaded `.plasmoid` file.)*

### 3. Grant headset access (one-time step)
Linux restricts direct USB HID access for normal user accounts. Install the udev rule bundled inside the widget so it can read battery status without root privileges:

```bash
sudo install -Dm644 \
  ~/.local/share/plasma/plasmoids/io.github.polygonprincess.corsairvirtuoso/contents/udev/70-corsair-virtuoso-xt.rules \
  /etc/udev/rules.d/70-corsair-virtuoso-xt.rules
sudo udevadm control --reload-rules
sudo udevadm trigger --subsystem-match=hidraw
```

*(If your receiver or USB-C cable is already plugged in and the widget doesn't pick it up right away, unplug and replug it once.)*

### 4. Add it to your panel
Right-click your panel → **Enter Edit Mode** → **Add Widgets** → search for **Corsair Virtuoso XT** and drag it onto your panel.

## Upgrading

Download the latest `corsair-virtuoso-xt-*-x86_64.plasmoid` file from Releases, then run:

```bash
kpackagetool6 --type Plasma/Applet --upgrade corsair-virtuoso-xt-*-x86_64.plasmoid
systemctl --user restart plasma-plasmashell.service
```

## Using the Widget

- **Left-click** the widget to open the popup with your exact percentage, connection mode, progress bar, and a manual refresh button.
- **Middle-click** the widget in the panel for an immediate refresh.
- **Panel icons:**
  - While charging in **Wireless** mode, a power-adapter icon (`ac-adapter-symbolic`) appears next to your green battery percentage.
  - While switched to **Wired USB** mode, a connector icon (`standard-connector`) appears next to your percentage instead.
  - When **Hide when asleep or disconnected** is enabled, the widget collapses out of sight whenever the headset is off or the receiver is unplugged—open **Panel Edit Mode** anytime if you need to move or configure it while hidden.

### Settings

Right-click the widget and choose **Configure Corsair Virtuoso XT**:

| Setting | Default | What It Does |
| :--- | :--- | :--- |
| **Poll interval** | `10 s` | How often to check battery level in the background (`5–300 s`) |
| **Show status text in panel** | On | Shows the percentage or status label beside the headset icon |
| **Hide when asleep or disconnected** | On | Automatically hides the widget from the panel when the headset is inactive |

## Building from Source

If you prefer to compile locally—or are running on a non-`x86_64` architecture—you'll need **Rust 1.78+** and `kpackagetool6`:

```bash
git clone [https://github.com/PolygonPrincess/corsair-virtuoso-plasmoid.git](https://github.com/PolygonPrincess/corsair-virtuoso-plasmoid.git)
cd corsair-virtuoso-plasmoid
./scripts/install.sh --install-udev
```

To rebuild and upgrade after pulling updates:

```bash
./scripts/install.sh
systemctl --user restart plasma-plasmashell.service
```

## Troubleshooting & Technical Details

### Supported USB Modes (Vendor ID `0x1b1c`)

| USB PID | Headset State | How It's Handled |
| :--- | :--- | :--- |
| `0x0a64` | 2.4 GHz Wireless Receiver | Reads battery and charge state wirelessly on HID interface `3` |
| `0x0a63` | USB-C plugged in (switch on **Wireless**) | Detects USB charging while the wireless receiver reports live percentage |
| `0x0a62` | USB-C plugged in (switch on **USB**) | Reads battery and charge state directly over USB on HID interface `3` |

### Debugging from the Terminal

You can run the bundled helper directly to inspect discovery, HID responses, and permissions:

```bash
~/.local/share/plasma/plasmoids/io.github.polygonprincess.corsairvirtuoso/contents/bin/corsair-virtuoso-status --debug
```

Available flags:

| Flag | Description |
| :--- | :--- |
| `--json` | Print single-line JSON status to `stdout` (default) |
| `--debug` | Print device discovery, raw HID frames, netlink events, and timings to `stderr` |
| `--timeout-ms <ms>` | Per-read HID timeout (`10–2000`, default `160`) |
| `--watch-once` | Wait for a USB/hidraw event or `--interval` timeout, print status once, and exit |
| `--interval <secs>` | Fallback wait interval for `--watch-once` (`5–3600`, default `30`) |

Example JSON output:

```json
{"state":"discharging","percent":66,"charging":false,"mode":"wireless","wired_usb_present":false}
```

Run the Rust unit test suite with `cargo test`.

## Uninstalling

```bash
kpackagetool6 --type Plasma/Applet --remove io.github.polygonprincess.corsairvirtuoso
sudo rm -f /etc/udev/rules.d/70-corsair-virtuoso-xt.rules
sudo udevadm control --reload-rules
```

## License

Licensed under [GPL-2.0-or-later](LICENSE).