use std::ffi::CString;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::protocol::{format_hex, REPORT_LEN};

pub struct HidrawTransport {
    fd: OwnedFd,
    path: PathBuf,
    timeout_ms: i32,
    debug: bool,
}

impl HidrawTransport {
    pub fn open(path: &Path, timeout_ms: i32, debug: bool) -> io::Result<Self> {
        let c_path = CString::new(path.as_os_str().as_bytes())
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "interior NUL in path"))?;
        let raw_fd = unsafe {
            libc::open(
                c_path.as_ptr(),
                libc::O_RDWR | libc::O_NONBLOCK | libc::O_CLOEXEC,
            )
        };
        if raw_fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let fd = unsafe { OwnedFd::from_raw_fd(raw_fd) };
        Ok(Self {
            fd,
            path: path.to_path_buf(),
            timeout_ms,
            debug,
        })
    }

    /// Drain any stale queued packets from the kernel hidraw ring buffer.
    pub fn drain(&self) {
        let mut buf = [0u8; REPORT_LEN];
        for _ in 0..64 {
            let n = unsafe {
                libc::read(
                    self.fd.as_raw_fd(),
                    buf.as_mut_ptr().cast::<libc::c_void>(),
                    buf.len(),
                )
            };
            if n <= 0 {
                break;
            }
            if self.debug {
                eprintln!(
                    "[debug] {} DRAIN ({}B): {}",
                    self.path.display(),
                    n,
                    format_hex(&buf[..n as usize])
                );
            }
        }
    }

    pub fn write_report(&self, packet: &[u8; REPORT_LEN]) -> io::Result<()> {
        self.drain();
        if self.debug {
            eprintln!(
                "[debug] {} TX: {}",
                self.path.display(),
                format_hex(&packet[..16])
            );
        }

        let deadline = Instant::now() + Duration::from_millis(self.timeout_ms.max(0) as u64);
        let mut written = 0usize;
        while written < packet.len() {
            let n = unsafe {
                libc::write(
                    self.fd.as_raw_fd(),
                    packet[written..].as_ptr().cast::<libc::c_void>(),
                    packet.len() - written,
                )
            };
            if n < 0 {
                let err = io::Error::last_os_error();
                if err.raw_os_error() == Some(libc::EINTR) {
                    continue;
                }
                if err.raw_os_error() == Some(libc::EAGAIN)
                    || err.raw_os_error() == Some(libc::EWOULDBLOCK)
                {
                    let now = Instant::now();
                    if now >= deadline {
                        return Err(io::Error::new(
                            io::ErrorKind::TimedOut,
                            "hidraw write timed out",
                        ));
                    }
                    let remaining_ms = deadline
                        .duration_since(now)
                        .as_millis()
                        .clamp(1, i32::MAX as u128) as i32;
                    let mut pfd = libc::pollfd {
                        fd: self.fd.as_raw_fd(),
                        events: libc::POLLOUT,
                        revents: 0,
                    };
                    let ret = unsafe { libc::poll(&mut pfd, 1, remaining_ms) };
                    if ret < 0 {
                        let poll_err = io::Error::last_os_error();
                        if poll_err.raw_os_error() == Some(libc::EINTR) {
                            continue;
                        }
                        return Err(poll_err);
                    }
                    if ret == 0 {
                        return Err(io::Error::new(
                            io::ErrorKind::TimedOut,
                            "hidraw write timed out",
                        ));
                    }
                    if (pfd.revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL)) != 0 {
                        return Err(io::Error::new(
                            io::ErrorKind::BrokenPipe,
                            "hidraw device disconnected or errored",
                        ));
                    }
                    continue;
                }
                return Err(err);
            }
            if n == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::WriteZero,
                    "zero-byte hidraw write",
                ));
            }
            written += n as usize;
        }
        Ok(())
    }

    pub fn read_report(&self, timeout_ms: i32) -> io::Result<Option<Vec<u8>>> {
        let deadline = Instant::now() + Duration::from_millis(timeout_ms.max(0) as u64);
        let start = Instant::now();

        loop {
            let now = Instant::now();
            if now >= deadline {
                return Ok(None);
            }
            let remaining_ms = deadline
                .duration_since(now)
                .as_millis()
                .clamp(1, i32::MAX as u128) as i32;

            let mut pfd = libc::pollfd {
                fd: self.fd.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };

            let ret = unsafe { libc::poll(&mut pfd, 1, remaining_ms) };
            if ret < 0 {
                let err = io::Error::last_os_error();
                if err.raw_os_error() == Some(libc::EINTR) {
                    continue;
                }
                return Err(err);
            }
            if ret == 0 {
                return Ok(None);
            }

            if (pfd.revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL)) != 0 {
                return Err(io::Error::new(
                    io::ErrorKind::BrokenPipe,
                    "hidraw device disconnected or errored",
                ));
            }

            if (pfd.revents & libc::POLLIN) != 0 {
                let mut buf = vec![0u8; REPORT_LEN];
                let n = unsafe {
                    libc::read(
                        self.fd.as_raw_fd(),
                        buf.as_mut_ptr().cast::<libc::c_void>(),
                        buf.len(),
                    )
                };
                if n < 0 {
                    let err = io::Error::last_os_error();
                    if err.raw_os_error() == Some(libc::EINTR)
                        || err.raw_os_error() == Some(libc::EAGAIN)
                        || err.raw_os_error() == Some(libc::EWOULDBLOCK)
                    {
                        continue;
                    }
                    return Err(err);
                }
                if n == 0 {
                    return Ok(None);
                }
                buf.truncate(n as usize);
                if self.debug {
                    eprintln!(
                        "[debug] {} RX ({}B in {}ms): {}",
                        self.path.display(),
                        n,
                        start.elapsed().as_millis(),
                        format_hex(&buf[..buf.len().min(20)])
                    );
                }
                return Ok(Some(buf));
            }
        }
    }

    pub fn query_with_timeout<T, F>(
        &self,
        packet: &[u8; REPORT_LEN],
        timeout_ms: i32,
        mut matcher: F,
    ) -> io::Result<(Option<T>, bool)>
    where
        F: FnMut(&[u8]) -> QueryMatch<T>,
    {
        self.write_report(packet)?;
        let deadline = Instant::now() + Duration::from_millis(timeout_ms.max(0) as u64);
        let mut saw_any = false;

        loop {
            let now = Instant::now();
            if now >= deadline {
                return Ok((None, saw_any));
            }
            let remaining = deadline
                .duration_since(now)
                .as_millis()
                .clamp(1, i32::MAX as u128) as i32;
            match self.read_report(remaining)? {
                Some(buf) => {
                    saw_any = true;
                    match matcher(&buf) {
                        QueryMatch::Matched(val) => return Ok((Some(val), true)),
                        QueryMatch::ErrorStatus => return Ok((None, true)),
                        QueryMatch::Ignore => {}
                    }
                }
                None => return Ok((None, saw_any)),
            }
        }
    }

    /// Write a query packet and read until `parse` returns `Some(T)` or the timeout expires.
    /// Returns `(parsed_value, saw_any_frame)`.
    pub fn query_matching<T, F>(
        &self,
        packet: &[u8; REPORT_LEN],
        mut parse: F,
    ) -> io::Result<(Option<T>, bool)>
    where
        F: FnMut(&[u8]) -> Option<T>,
    {
        self.query_with_timeout(packet, self.timeout_ms, |buf| match parse(buf) {
            Some(val) => QueryMatch::Matched(val),
            None => QueryMatch::Ignore,
        })
    }
}

pub enum QueryMatch<T> {
    Matched(T),
    ErrorStatus,
    Ignore,
}

/// RAII exclusive `flock` guard serializing active `/dev/hidraw*` I/O across
/// concurrent invocations (e.g. background `--watch-once` and manual refresh).
pub struct HidLockGuard {
    fd: OwnedFd,
}

impl HidLockGuard {
    pub fn acquire(debug: bool) -> Option<Self> {
        let lock_path = match std::env::var_os("XDG_RUNTIME_DIR") {
            Some(dir) if !dir.is_empty() => PathBuf::from(dir).join("corsair-virtuoso-status.lock"),
            _ => {
                let euid = unsafe { libc::geteuid() };
                PathBuf::from(format!("/tmp/corsair-virtuoso-status-{euid}.lock"))
            }
        };

        let Ok(c_path) = CString::new(lock_path.as_os_str().as_bytes()) else {
            return None;
        };

        let raw_fd = unsafe {
            libc::open(
                c_path.as_ptr(),
                libc::O_CREAT | libc::O_RDWR | libc::O_CLOEXEC | libc::O_NOFOLLOW,
                0o600,
            )
        };
        if raw_fd < 0 {
            if debug {
                eprintln!(
                    "[debug] failed to open lockfile {}: {}",
                    lock_path.display(),
                    io::Error::last_os_error()
                );
            }
            return None;
        }
        let fd = unsafe { OwnedFd::from_raw_fd(raw_fd) };

        loop {
            let ret = unsafe { libc::flock(fd.as_raw_fd(), libc::LOCK_EX) };
            if ret == 0 {
                break;
            }
            let err = io::Error::last_os_error();
            if err.raw_os_error() == Some(libc::EINTR) {
                continue;
            }
            if debug {
                eprintln!(
                    "[debug] failed to lock {}: {err}",
                    lock_path.display()
                );
            }
            return None;
        }

        if debug {
            eprintln!("[debug] acquired HID lock {}", lock_path.display());
        }

        Some(Self { fd })
    }
}

impl Drop for HidLockGuard {
    fn drop(&mut self) {
        unsafe {
            libc::flock(self.fd.as_raw_fd(), libc::LOCK_UN);
        }
    }
}
