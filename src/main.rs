mod discovery;
mod protocol;
mod state;
mod transport;
mod watch;

use std::env;
use std::process;
use std::time::{Duration, Instant};

use discovery::{discover_devices, DeviceKind};
use protocol::{
    build_battery_query, build_charge_query, build_probe_packet, is_valid_probe_reply,
    parse_battery_reply, parse_charge_reply, parse_query_error_status, resolve_status,
    ChargeState, ResolutionInput, EP_DIRECT, EP_HEADSET,
};
use state::{ConnectionMode, DeviceState, DeviceStatus};
use transport::{HidLockGuard, HidrawTransport, QueryMatch};
use watch::WatchWakeReason;

struct CliArgs {
    debug: bool,
    timeout_ms: i32,
    watch_once: bool,
    interval_secs: u64,
}

fn parse_args() -> Result<CliArgs, i32> {
    let mut debug = false;
    let mut timeout_ms: i32 = 160;
    let mut watch_once = false;
    let mut interval_secs: u64 = 30;
    let mut args = env::args().skip(1);

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--json" => {}
            "--debug" => debug = true,
            "--watch-once" => watch_once = true,
            "--interval" => {
                let Some(val) = args.next() else {
                    eprintln!("error: --interval requires a value");
                    return Err(2);
                };
                match val.parse::<u64>() {
                    Ok(secs) => interval_secs = secs.clamp(5, 3600),
                    Err(_) => {
                        eprintln!("error: invalid --interval value: {val}");
                        return Err(2);
                    }
                }
            }
            "--timeout-ms" => {
                let Some(val) = args.next() else {
                    eprintln!("error: --timeout-ms requires a value");
                    return Err(2);
                };
                match val.parse::<i32>() {
                    Ok(ms) => timeout_ms = ms.clamp(10, 2000),
                    Err(_) => {
                        eprintln!("error: invalid --timeout-ms value: {val}");
                        return Err(2);
                    }
                }
            }
            "-h" | "--help" => {
                println!(
                    "Usage: corsair-virtuoso-status [--json] [--debug] [--timeout-ms <ms>] [--watch-once] [--interval <secs>]"
                );
                return Err(0);
            }
            other => {
                eprintln!("error: unknown argument: {other}");
                return Err(2);
            }
        }
    }

    Ok(CliArgs {
        debug,
        timeout_ms,
        watch_once,
        interval_secs,
    })
}

fn poll_battery_and_charge(
    transport: &HidrawTransport,
    endpoint: u8,
    read_timeout_ms: i32,
) -> (Option<u8>, Option<ChargeState>) {
    let mut valid_readings = 0usize;
    let mut last_battery: Option<u8> = None;

    for attempt in 0..3 {
        let mut got_error = false;
        match transport.query_with_timeout(
            &build_battery_query(endpoint),
            read_timeout_ms,
            |buf| {
                if let Some(pct) = parse_battery_reply(buf, Some(endpoint)) {
                    QueryMatch::Matched(pct)
                } else if parse_query_error_status(buf, Some(endpoint)).is_some() {
                    got_error = true;
                    QueryMatch::ErrorStatus
                } else {
                    QueryMatch::Ignore
                }
            },
        ) {
            Ok((Some(pct), _saw_any)) => {
                last_battery = Some(pct);
                valid_readings += 1;
                if valid_readings >= 2 {
                    break;
                }
            }
            Ok((None, saw_any)) => {
                // If the first attempt received nothing at all, an error status, or failed,
                // short-circuit immediately without running a second 0x10 charge query.
                if attempt == 0 && (!saw_any || got_error) {
                    return (None, None);
                }
            }
            Err(_) => {
                if attempt == 0 {
                    return (None, None);
                }
                break;
            }
        }
    }

    let charge_state = transport
        .query_with_timeout(&build_charge_query(endpoint), read_timeout_ms, |buf| {
            if let Some(chg) = parse_charge_reply(buf, Some(endpoint)) {
                QueryMatch::Matched(chg)
            } else if parse_query_error_status(buf, Some(endpoint)).is_some() {
                QueryMatch::ErrorStatus
            } else {
                QueryMatch::Ignore
            }
        })
        .ok()
        .and_then(|(val, _)| val);

    (last_battery, charge_state)
}

fn run(args: &CliArgs) -> DeviceStatus {
    let _lock = HidLockGuard::acquire(args.debug);
    let discovery = discover_devices(args.debug);

    if !discovery.wired_usb_present && !discovery.wireless_usb_present {
        return DeviceStatus::disconnected();
    }

    let mut active_mode = ConnectionMode::None;
    let mut battery_percent = None;
    let mut charge_state = None;
    let mut probed_kind: Option<DeviceKind> = None;

    for cand in &discovery.candidates {
        if probed_kind == Some(cand.kind) {
            continue;
        }

        let transport = match HidrawTransport::open(&cand.path, args.timeout_ms, args.debug) {
            Ok(t) => t,
            Err(err) => {
                if args.debug {
                    eprintln!("[debug] failed to open {}: {err}", cand.path.display());
                }
                continue;
            }
        };

        let probe_ok = match transport
            .query_matching(&build_probe_packet(), |buf| {
                is_valid_probe_reply(buf).then_some(true)
            }) {
            Ok((Some(true), _)) => true,
            Ok(_) => false,
            Err(err) => {
                if args.debug {
                    eprintln!("[debug] probe error on {}: {err}", cand.path.display());
                }
                false
            }
        };

        if !probe_ok {
            if args.debug {
                eprintln!("[debug] {} did not respond to V2W probe", cand.path.display());
            }
            continue;
        }

        probed_kind = Some(cand.kind);
        let (target_ep, mode) = match cand.kind {
            DeviceKind::Wired => (EP_DIRECT, ConnectionMode::Wired),
            DeviceKind::Wireless => (EP_HEADSET, ConnectionMode::Wireless),
        };
        active_mode = mode;

        let (bat, chg) = poll_battery_and_charge(&transport, target_ep, args.timeout_ms);
        if bat.is_some() || chg.is_some() {
            battery_percent = bat;
            charge_state = chg;
            break;
        }
    }

    resolve_status(ResolutionInput {
        wired_usb_present: discovery.wired_usb_present,
        wireless_usb_present: discovery.wireless_usb_present,
        active_mode,
        battery_percent,
        charge_state,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WatchRetryPolicy {
    None,
    DeviceAdded { attempts: usize, delay_ms: u64 },
    DeviceRemoved { delay_ms: u64 },
}

fn retry_policy_for(
    wake_reason: Option<WatchWakeReason>,
    status: &DeviceStatus,
) -> WatchRetryPolicy {
    if status.state != DeviceState::OffOrSleeping || status.wired_usb_present {
        return WatchRetryPolicy::None;
    }

    match wake_reason {
        Some(WatchWakeReason::DeviceAdded) => WatchRetryPolicy::DeviceAdded {
            attempts: 3,
            delay_ms: 1000,
        },
        Some(WatchWakeReason::DeviceRemoved) if status.mode == ConnectionMode::Wireless => {
            WatchRetryPolicy::DeviceRemoved { delay_ms: 1500 }
        }
        _ => WatchRetryPolicy::None,
    }
}

fn main() {
    let args = match parse_args() {
        Ok(a) => a,
        Err(code) => process::exit(code),
    };

    let wake_reason = if args.watch_once {
        Some(watch::wait_once(args.interval_secs, args.debug))
    } else {
        None
    };

    let query_start = Instant::now();
    let debug = args.debug;
    let mut status = run(&args);

    match retry_policy_for(wake_reason, &status) {
        WatchRetryPolicy::DeviceAdded { attempts, delay_ms } => {
            for attempt in 1..=attempts {
                if debug {
                    eprintln!(
                        "[debug] receiver added but headset not linked yet; retrying in {delay_ms}ms ({attempt}/{attempts})"
                    );
                }
                std::thread::sleep(Duration::from_millis(delay_ms));
                status = run(&args);
                if status.state != DeviceState::OffOrSleeping || status.wired_usb_present {
                    break;
                }
            }
        }
        WatchRetryPolicy::DeviceRemoved { delay_ms } => {
            if debug {
                eprintln!("[debug] post-unplug wireless radio handoff retry in {delay_ms}ms");
            }
            std::thread::sleep(Duration::from_millis(delay_ms));
            status = run(&args);
        }
        WatchRetryPolicy::None => {}
    }

    match serde_json::to_string(&status) {
        Ok(json) => println!("{json}"),
        Err(err) => {
            eprintln!("error: failed to serialize status: {err}");
            process::exit(1);
        }
    }

    if debug {
        eprintln!(
            "[debug] query elapsed: {}ms",
            query_start.elapsed().as_millis()
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_status(
        state: DeviceState,
        mode: ConnectionMode,
        wired_usb_present: bool,
    ) -> DeviceStatus {
        DeviceStatus {
            state,
            percent: None,
            charging: state == DeviceState::Charging,
            mode,
            wired_usb_present,
        }
    }

    #[test]
    fn retry_policy_triggers_on_device_added_and_removed_when_asleep() {
        let asleep_wireless = make_status(DeviceState::OffOrSleeping, ConnectionMode::Wireless, false);

        assert_eq!(
            retry_policy_for(Some(WatchWakeReason::DeviceAdded), &asleep_wireless),
            WatchRetryPolicy::DeviceAdded {
                attempts: 3,
                delay_ms: 1000
            }
        );
        assert_eq!(
            retry_policy_for(Some(WatchWakeReason::DeviceRemoved), &asleep_wireless),
            WatchRetryPolicy::DeviceRemoved { delay_ms: 1500 }
        );
    }

    #[test]
    fn retry_policy_skips_wired_disconnected_active_and_interval() {
        let asleep_wired = make_status(DeviceState::OffOrSleeping, ConnectionMode::Wireless, true);
        assert_eq!(
            retry_policy_for(Some(WatchWakeReason::DeviceAdded), &asleep_wired),
            WatchRetryPolicy::None
        );
        assert_eq!(
            retry_policy_for(Some(WatchWakeReason::DeviceRemoved), &asleep_wired),
            WatchRetryPolicy::None
        );

        let disconnected = DeviceStatus::disconnected();
        assert_eq!(
            retry_policy_for(Some(WatchWakeReason::DeviceAdded), &disconnected),
            WatchRetryPolicy::None
        );
        assert_eq!(
            retry_policy_for(Some(WatchWakeReason::DeviceRemoved), &disconnected),
            WatchRetryPolicy::None
        );

        let active = make_status(DeviceState::Discharging, ConnectionMode::Wireless, false);
        assert_eq!(
            retry_policy_for(Some(WatchWakeReason::DeviceAdded), &active),
            WatchRetryPolicy::None
        );

        let asleep_wireless = make_status(DeviceState::OffOrSleeping, ConnectionMode::Wireless, false);
        assert_eq!(
            retry_policy_for(Some(WatchWakeReason::IntervalElapsed), &asleep_wireless),
            WatchRetryPolicy::None
        );
        assert_eq!(
            retry_policy_for(Some(WatchWakeReason::PollError), &asleep_wireless),
            WatchRetryPolicy::None
        );
        assert_eq!(retry_policy_for(None, &asleep_wireless), WatchRetryPolicy::None);
    }
}
