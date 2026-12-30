use std::fs;
use std::path::{Path, PathBuf};

pub const CORSAIR_VID: u16 = 0x1b1c;
pub const PID_WIRED_USB: u16 = 0x0a62;
pub const PID_WIRED_CHARGING: u16 = 0x0a63;
pub const PID_WIRELESS: u16 = 0x0a64;

pub fn is_corsair_virtuoso_pid(pid: u16) -> bool {
    matches!(pid, PID_WIRED_USB | PID_WIRED_CHARGING | PID_WIRELESS)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum DeviceKind {
    Wired,
    Wireless,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HidrawCandidate {
    pub path: PathBuf,
    pub pid: u16,
    pub interface: u8,
    pub kind: DeviceKind,
}

#[derive(Debug, Clone)]
pub struct DiscoveryResult {
    pub wired_usb_present: bool,
    pub wireless_usb_present: bool,
    pub candidates: Vec<HidrawCandidate>,
}

fn read_trimmed(path: &Path) -> Option<String> {
    fs::read_to_string(path).ok().map(|s| s.trim().to_string())
}

fn parse_hex_u16(s: &str) -> Option<u16> {
    u16::from_str_radix(s.trim().trim_start_matches("0x"), 16).ok()
}

fn parse_hex_u8(s: &str) -> Option<u8> {
    u8::from_str_radix(s.trim().trim_start_matches("0x"), 16).ok()
}

/// Parse `HID_ID=BBBB:VVVVVVVV:PPPPPPPP` from a sysfs `uevent` file.
pub fn parse_hid_id(uevent: &str) -> Option<(u16, u16)> {
    for line in uevent.lines() {
        if let Some(rest) = line.strip_prefix("HID_ID=") {
            let mut parts = rest.split(':');
            let _bus = parts.next()?;
            let vid_str = parts.next()?;
            let pid_str = parts.next()?;
            let vid = u32::from_str_radix(vid_str.trim(), 16).ok()?;
            let pid = u32::from_str_radix(pid_str.trim(), 16).ok()?;
            return Some((vid as u16, pid as u16));
        }
    }
    None
}

fn find_interface_number(sysfs_device: &Path) -> Option<u8> {
    let canonical = fs::canonicalize(sysfs_device).ok()?;
    for ancestor in canonical.ancestors() {
        let iface_file = ancestor.join("bInterfaceNumber");
        if let Some(raw) = read_trimmed(&iface_file) {
            if let Some(iface) = parse_hex_u8(&raw) {
                return Some(iface);
            }
        }
    }
    None
}

pub fn sort_candidates(candidates: &mut [HidrawCandidate]) {
    candidates.sort_by(|a, b| {
        a.kind
            .cmp(&b.kind)
            .then_with(|| a.interface.cmp(&b.interface))
            .then_with(|| a.path.cmp(&b.path))
    });
}

pub fn discover_devices(debug: bool) -> DiscoveryResult {
    let mut wired_usb_present = false;
    let mut wireless_usb_present = false;

    if let Ok(entries) = fs::read_dir("/sys/bus/usb/devices") {
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(vid_str) = read_trimmed(&path.join("idVendor")) else {
                continue;
            };
            let Some(pid_str) = read_trimmed(&path.join("idProduct")) else {
                continue;
            };
            let (Some(vid), Some(pid)) = (parse_hex_u16(&vid_str), parse_hex_u16(&pid_str)) else {
                continue;
            };
            if vid == CORSAIR_VID {
                if pid == PID_WIRED_USB || pid == PID_WIRED_CHARGING {
                    wired_usb_present = true;
                } else if pid == PID_WIRELESS {
                    wireless_usb_present = true;
                }
            }
        }
    }

    let mut candidates = Vec::new();
    if let Ok(entries) = fs::read_dir("/sys/class/hidraw") {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name_str = name.to_string_lossy();
            if !name_str.starts_with("hidraw") {
                continue;
            }

            let device_dir = entry.path().join("device");
            let Some(uevent) = read_trimmed(&device_dir.join("uevent")) else {
                continue;
            };
            let Some((vid, pid)) = parse_hid_id(&uevent) else {
                continue;
            };
            if vid != CORSAIR_VID {
                continue;
            }

            let kind = match pid {
                PID_WIRED_USB => DeviceKind::Wired,
                PID_WIRELESS => DeviceKind::Wireless,
                PID_WIRED_CHARGING => {
                    if debug {
                        eprintln!(
                            "[debug] skipping /dev/{name_str} (pid={pid:#06x}): charging-only USB device"
                        );
                    }
                    continue;
                }
                _ => continue,
            };

            let Some(interface) = find_interface_number(&device_dir) else {
                continue;
            };
            if interface != 3 && interface != 4 {
                if debug {
                    eprintln!(
                        "[debug] skipping /dev/{name_str} (pid={pid:#06x}, iface={interface}): not iface 3 or 4"
                    );
                }
                continue;
            }

            candidates.push(HidrawCandidate {
                path: PathBuf::from("/dev").join(&name),
                pid,
                interface,
                kind,
            });
        }
    }

    sort_candidates(&mut candidates);

    if debug {
        eprintln!(
            "[debug] usb_present wired={wired_usb_present} wireless={wireless_usb_present} candidates={}",
            candidates.len()
        );
        for c in &candidates {
            eprintln!(
                "[debug] candidate {} pid={:#06x} iface={} kind={:?}",
                c.path.display(),
                c.pid,
                c.interface,
                c.kind
            );
        }
    }

    DiscoveryResult {
        wired_usb_present,
        wireless_usb_present,
        candidates,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hid_id_from_uevent() {
        let uevent = "\
DRIVER=hid-generic
HID_ID=0003:00001B1C:00000A64
HID_NAME=Corsair CORSAIR VIRTUOSO XT Wireless Gaming Receiver
";
        assert_eq!(parse_hid_id(uevent), Some((0x1b1c, 0x0a64)));
        assert_eq!(parse_hid_id("DRIVER=hid-generic\n"), None);
    }

    #[test]
    fn sorts_wired_before_wireless_and_iface_3_before_4() {
        let mut list = vec![
            HidrawCandidate {
                path: PathBuf::from("/dev/hidraw3"),
                pid: PID_WIRELESS,
                interface: 4,
                kind: DeviceKind::Wireless,
            },
            HidrawCandidate {
                path: PathBuf::from("/dev/hidraw2"),
                pid: PID_WIRELESS,
                interface: 3,
                kind: DeviceKind::Wireless,
            },
            HidrawCandidate {
                path: PathBuf::from("/dev/hidraw18"),
                pid: PID_WIRED_USB,
                interface: 4,
                kind: DeviceKind::Wired,
            },
            HidrawCandidate {
                path: PathBuf::from("/dev/hidraw17"),
                pid: PID_WIRED_USB,
                interface: 3,
                kind: DeviceKind::Wired,
            },
        ];

        sort_candidates(&mut list);
        assert_eq!(
            list.iter().map(|c| (c.pid, c.interface)).collect::<Vec<_>>(),
            vec![
                (PID_WIRED_USB, 3),
                (PID_WIRED_USB, 4),
                (PID_WIRELESS, 3),
                (PID_WIRELESS, 4),
            ]
        );
    }
}
