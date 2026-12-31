use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::ptr;
use std::time::{Duration, Instant};

use crate::discovery::{is_corsair_virtuoso_pid, CORSAIR_VID};

const ADD_DEBOUNCE_QUIET: Duration = Duration::from_millis(250);
const ADD_DEBOUNCE_MAX: Duration = Duration::from_millis(750);
const REMOVE_DEBOUNCE_QUIET: Duration = Duration::from_millis(50);
const REMOVE_DEBOUNCE_MAX: Duration = Duration::from_millis(150);

pub fn debounce_window(saw_add: bool) -> (Duration, Duration) {
    if saw_add {
        (ADD_DEBOUNCE_QUIET, ADD_DEBOUNCE_MAX)
    } else {
        (REMOVE_DEBOUNCE_QUIET, REMOVE_DEBOUNCE_MAX)
    }
}

pub fn compute_debounce_deadline(
    first_match: Instant,
    latest_match: Instant,
    saw_add: bool,
) -> Instant {
    let (quiet, max_window) = debounce_window(saw_add);
    (latest_match + quiet).min(first_match + max_window)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WatchWakeReason {
    IntervalElapsed,
    DeviceAdded,
    DeviceRemoved,
    PollError,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UeventAction {
    Added,
    Removed,
}

fn parse_hex_u16(s: &str) -> Option<u16> {
    u16::from_str_radix(s.trim().trim_start_matches("0x"), 16).ok()
}

fn match_colon_vid_pid(segment: &str) -> bool {
    let base = segment.split('.').next().unwrap_or(segment);
    let mut parts = base.split(':');
    let Some(_bus) = parts.next() else {
        return false;
    };
    let Some(vid_str) = parts.next() else {
        return false;
    };
    let Some(pid_str) = parts.next() else {
        return false;
    };
    if parts.next().is_some() {
        return false;
    }
    let (Some(vid), Some(pid)) = (parse_hex_u16(vid_str), parse_hex_u16(pid_str)) else {
        return false;
    };
    vid == CORSAIR_VID && is_corsair_virtuoso_pid(pid)
}

pub fn classify_corsair_uevent(raw: &[u8]) -> Option<UeventAction> {
    let mut action: Option<UeventAction> = None;
    let mut subsystem_ok = false;
    let mut id_ok = false;

    for token_bytes in raw.split(|&b| b == 0) {
        if token_bytes.is_empty() {
            continue;
        }
        let Ok(token) = std::str::from_utf8(token_bytes) else {
            continue;
        };

        if let Some(act) = token.strip_prefix("ACTION=") {
            action = match act {
                "add" | "bind" => Some(UeventAction::Added),
                "remove" | "unbind" => Some(UeventAction::Removed),
                _ => None,
            };
        } else if let Some(subsys) = token.strip_prefix("SUBSYSTEM=") {
            subsystem_ok = matches!(subsys, "usb" | "hidraw");
        } else if let Some(prod) = token.strip_prefix("PRODUCT=") {
            let mut parts = prod.split('/');
            if let (Some(vid_str), Some(pid_str)) = (parts.next(), parts.next()) {
                if let (Some(vid), Some(pid)) = (parse_hex_u16(vid_str), parse_hex_u16(pid_str)) {
                    if vid == CORSAIR_VID && is_corsair_virtuoso_pid(pid) {
                        id_ok = true;
                    }
                }
            }
        } else if let Some(hid_id) = token.strip_prefix("HID_ID=") {
            if match_colon_vid_pid(hid_id) {
                id_ok = true;
            }
        } else if let Some(devpath) = token.strip_prefix("DEVPATH=") {
            if devpath.split('/').any(match_colon_vid_pid) {
                id_ok = true;
            }
        }
    }

    if subsystem_ok && id_ok {
        action
    } else {
        None
    }
}

pub fn classify_wake_reason(saw_add: bool, saw_remove: bool) -> WatchWakeReason {
    if saw_remove && !saw_add {
        WatchWakeReason::DeviceRemoved
    } else if saw_add || saw_remove {
        WatchWakeReason::DeviceAdded
    } else {
        WatchWakeReason::IntervalElapsed
    }
}

fn open_netlink_uevent_socket() -> io::Result<OwnedFd> {
    let raw_fd = unsafe {
        libc::socket(
            libc::AF_NETLINK,
            libc::SOCK_DGRAM | libc::SOCK_NONBLOCK | libc::SOCK_CLOEXEC,
            libc::NETLINK_KOBJECT_UEVENT,
        )
    };
    if raw_fd < 0 {
        return Err(io::Error::last_os_error());
    }
    let fd = unsafe { OwnedFd::from_raw_fd(raw_fd) };

    let mut addr: libc::sockaddr_nl = unsafe { std::mem::zeroed() };
    addr.nl_family = libc::AF_NETLINK as libc::sa_family_t;
    addr.nl_pid = 0;
    addr.nl_groups = 1;

    let ret = unsafe {
        libc::bind(
            fd.as_raw_fd(),
            (&addr as *const libc::sockaddr_nl).cast::<libc::sockaddr>(),
            std::mem::size_of::<libc::sockaddr_nl>() as libc::socklen_t,
        )
    };
    if ret < 0 {
        return Err(io::Error::last_os_error());
    }

    Ok(fd)
}

fn sleep_poll(duration: Duration) {
    let deadline = Instant::now() + duration;
    loop {
        let now = Instant::now();
        if now >= deadline {
            break;
        }
        let ms = deadline
            .duration_since(now)
            .as_millis()
            .clamp(1, i32::MAX as u128) as i32;
        let ret = unsafe { libc::poll(ptr::null_mut(), 0, ms) };
        if ret < 0 {
            let err = io::Error::last_os_error();
            if err.raw_os_error() == Some(libc::EINTR) {
                continue;
            }
            break;
        }
    }
}

pub fn wait_once(interval_secs: u64, debug: bool) -> WatchWakeReason {
    unsafe {
        libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM, 0, 0, 0);
    }

    let fd = match open_netlink_uevent_socket() {
        Ok(fd) => fd,
        Err(err) => {
            if debug {
                eprintln!("[debug] netlink uevent open/bind failed ({err}); falling back to sleep");
            }
            sleep_poll(Duration::from_secs(interval_secs));
            return WatchWakeReason::IntervalElapsed;
        }
    };

    if debug {
        eprintln!("[debug] netlink watcher armed (interval={interval_secs}s)");
    }

    let overall_deadline = Instant::now() + Duration::from_secs(interval_secs);
    let mut first_match: Option<Instant> = None;
    let mut debounce_deadline: Option<Instant> = None;
    let mut saw_add = false;
    let mut saw_remove = false;
    let mut buf = [0u8; 8192];

    loop {
        let now = Instant::now();
        let effective_deadline = match (first_match, debounce_deadline) {
            (Some(first), Some(debounce)) => {
                let (_, max_window) = debounce_window(saw_add);
                debounce.min(first + max_window).min(overall_deadline)
            }
            _ => overall_deadline,
        };

        if now >= effective_deadline {
            let reason = classify_wake_reason(saw_add, saw_remove);
            if debug {
                eprintln!("[debug] watcher waking ({reason:?}); running query");
            }
            return reason;
        }

        let remaining_ms = effective_deadline
            .duration_since(now)
            .as_millis()
            .clamp(1, i32::MAX as u128) as i32;

        let mut pfd = libc::pollfd {
            fd: fd.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };

        let ret = unsafe { libc::poll(&mut pfd, 1, remaining_ms) };
        if ret < 0 {
            let err = io::Error::last_os_error();
            if err.raw_os_error() == Some(libc::EINTR) {
                continue;
            }
            if debug {
                eprintln!("[debug] netlink poll error: {err}");
            }
            return WatchWakeReason::PollError;
        }

        if ret == 0 {
            continue;
        }

        if (pfd.revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL)) != 0 {
            if debug {
                eprintln!(
                    "[debug] netlink socket error/hangup (revents={:#x})",
                    pfd.revents
                );
            }
            return WatchWakeReason::PollError;
        }

        if (pfd.revents & libc::POLLIN) == 0 {
            continue;
        }

        loop {
            let n = unsafe {
                libc::recv(
                    fd.as_raw_fd(),
                    buf.as_mut_ptr().cast::<libc::c_void>(),
                    buf.len(),
                    0,
                )
            };
            if n < 0 {
                let err = io::Error::last_os_error();
                if err.raw_os_error() == Some(libc::EINTR) {
                    continue;
                }
                break;
            }
            if n == 0 {
                break;
            }

            if let Some(action) = classify_corsair_uevent(&buf[..n as usize]) {
                match action {
                    UeventAction::Added => saw_add = true,
                    UeventAction::Removed => saw_remove = true,
                }
                let hit = Instant::now();
                let first = *first_match.get_or_insert(hit);
                debounce_deadline = Some(compute_debounce_deadline(first, hit, saw_add));
                if debug {
                    eprintln!("[debug] matched Corsair uevent ({action:?}); debouncing");
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_uevent(fields: &[&str]) -> Vec<u8> {
        let mut raw = Vec::new();
        for f in fields {
            raw.extend_from_slice(f.as_bytes());
            raw.push(0);
        }
        raw
    }

    #[test]
    fn classifies_usb_and_hidraw_corsair_uevents() {
        assert_eq!(
            classify_corsair_uevent(&make_uevent(&[
                "ACTION=add",
                "SUBSYSTEM=usb",
                "PRODUCT=1b1c/a62/0",
            ])),
            Some(UeventAction::Added)
        );

        assert_eq!(
            classify_corsair_uevent(&make_uevent(&[
                "ACTION=remove",
                "SUBSYSTEM=usb",
                "PRODUCT=1b1c/a63/0",
            ])),
            Some(UeventAction::Removed)
        );

        assert_eq!(
            classify_corsair_uevent(&make_uevent(&[
                "ACTION=bind",
                "SUBSYSTEM=usb",
                "PRODUCT=1b1c/0a64/100",
            ])),
            Some(UeventAction::Added)
        );

        assert_eq!(
            classify_corsair_uevent(&make_uevent(&[
                "ACTION=add",
                "SUBSYSTEM=hidraw",
                "HID_ID=0003:00001B1C:00000A64",
            ])),
            Some(UeventAction::Added)
        );

        assert_eq!(
            classify_corsair_uevent(&make_uevent(&[
                "ACTION=remove",
                "SUBSYSTEM=hidraw",
                "DEVPATH=/devices/pci0000:00/0000:00:02.1/0000:0f:00.0/usb6/6-2/6-2:1.0/0003:1B1C:0A63.0017/hidraw/hidraw17",
            ])),
            Some(UeventAction::Removed)
        );
    }

    #[test]
    fn rejects_unrelated_or_ignored_uevents() {
        assert_eq!(
            classify_corsair_uevent(&make_uevent(&[
                "ACTION=add",
                "SUBSYSTEM=usb",
                "PRODUCT=1532/266/200",
            ])),
            None
        );

        assert_eq!(
            classify_corsair_uevent(&make_uevent(&[
                "ACTION=add",
                "SUBSYSTEM=usb",
                "PRODUCT=1b1c/1b27/100",
            ])),
            None
        );

        assert_eq!(
            classify_corsair_uevent(&make_uevent(&[
                "ACTION=change",
                "SUBSYSTEM=usb",
                "PRODUCT=1b1c/a62/0",
            ])),
            None
        );

        assert_eq!(
            classify_corsair_uevent(&make_uevent(&[
                "ACTION=add",
                "SUBSYSTEM=sound",
                "DEVPATH=/devices/pci0000:00/usb6/6-2/0003:1B1C:0A62.0017/sound/card1",
            ])),
            None
        );
    }

    #[test]
    fn classifies_wake_reasons() {
        assert_eq!(
            classify_wake_reason(false, false),
            WatchWakeReason::IntervalElapsed
        );
        assert_eq!(
            classify_wake_reason(false, true),
            WatchWakeReason::DeviceRemoved
        );
        assert_eq!(
            classify_wake_reason(true, false),
            WatchWakeReason::DeviceAdded
        );
        assert_eq!(
            classify_wake_reason(true, true),
            WatchWakeReason::DeviceAdded
        );
    }

    #[test]
    fn split_debounce_windows_and_promotion() {
        assert_eq!(
            debounce_window(false),
            (Duration::from_millis(50), Duration::from_millis(150))
        );
        assert_eq!(
            debounce_window(true),
            (Duration::from_millis(250), Duration::from_millis(750))
        );

        let t0 = Instant::now();

        // Remove-only burst: +50ms quiet, capped at +150ms max
        assert_eq!(
            compute_debounce_deadline(t0, t0, false),
            t0 + Duration::from_millis(50)
        );
        assert_eq!(
            compute_debounce_deadline(t0, t0 + Duration::from_millis(120), false),
            t0 + Duration::from_millis(150)
        );

        // Mid-burst promotion: remove at t0, then add at t0 + 30ms -> promoted to +250ms quiet (t0 + 280ms), max +750ms
        let t_add = t0 + Duration::from_millis(30);
        assert_eq!(
            compute_debounce_deadline(t0, t_add, true),
            t0 + Duration::from_millis(280)
        );
        assert_eq!(
            compute_debounce_deadline(t0, t0 + Duration::from_millis(600), true),
            t0 + Duration::from_millis(750)
        );
    }
}
