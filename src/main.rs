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
use transport::{HidLockGuard, HidrawTransport, QueryMatch, SoftwareModeGuard};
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

struct PollResult {
    battery: Option<u8>,
    charge: Option<ChargeState>,
    explicit_error: bool,
}

fn poll_battery_and_charge(
    transport: &HidrawTransport,
    endpoint: u8,
    read_timeout_ms: i32,
) -> PollResult {
    let mut valid_readings = 0usize;
    let mut last_battery: Option<u8> = None;
    let mut explicit_error = false;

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
                if got_error {
                    explicit_error = true;
                }
                // If the first attempt received nothing at all or an error status,
                // stop early so sleeping/off latency stays well under 500 ms.
                if attempt == 0 && (!saw_any || got_error) {
                    break;
                }
            }
            Err(_) => break,
        }
    }

    let mut charge_error = false;
    let charge_state = transport
        .query_with_timeout(&build_charge_query(endpoint), read_timeout_ms, |buf| {
            if let Some(chg) = parse_charge_reply(buf, Some(endpoint)) {
                QueryMatch::Matched(chg)
            } else if parse_query_error_status(buf, Some(endpoint)).is_some() {
                charge_error = true;
                QueryMatch::ErrorStatus
            } else {
                QueryMatch::Ignore
            }
        })
        .ok()
        .and_then(|(val, _)| val);

    if charge_error {
        explicit_error = true;
    }

    PollResult {
        battery: last_battery,
        charge: charge_state,
        explicit_error,
    }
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

        let mut res = poll_battery_and_charge(&transport, target_ep, args.timeout_ms);
        if res.battery.is_none() && res.charge.is_none() {
            if res.explicit_error {
                if args.debug {
                    eprintln!(
                        "[debug] {} explicit error status received; skipping software-mode fallback",
                        cand.path.display()
                    );
                }
            } else if let Ok(_guard) = SoftwareModeGuard::enter(&transport, target_ep) {
                res = poll_battery_and_charge(&transport, target_ep, args.timeout_ms);
            }
        }

        if res.battery.is_some() || res.charge.is_some() {
            battery_percent = res.battery;
            charge_state = res.charge;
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

    if wake_reason == Some(WatchWakeReason::DeviceRemoved)
        && status.state == DeviceState::OffOrSleeping
        && status.mode == ConnectionMode::Wireless
        && !status.wired_usb_present
    {
        if debug {
            eprintln!("[debug] post-unplug wireless radio handoff retry in 1500ms");
        }
        std::thread::sleep(Duration::from_millis(1500));
        status = run(&args);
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
