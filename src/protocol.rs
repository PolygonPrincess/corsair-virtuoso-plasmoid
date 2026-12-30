use crate::state::{ConnectionMode, DeviceState, DeviceStatus};

pub const REPORT_LEN: usize = 65;

pub const EP_DIRECT: u8 = 0x08;
pub const EP_HEADSET: u8 = 0x09;

pub const CMD_MODE: u8 = 0x01;
pub const CMD_QUERY: u8 = 0x02;

pub const OP_BATTERY: u8 = 0x0f;
pub const OP_CHARGE: u8 = 0x10;
pub const OP_HEARTBEAT: u8 = 0x12;
pub const OP_PROBE: u8 = 0x13;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChargeState {
    Charging,
    Discharging,
    Charged,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResolutionInput {
    pub wired_usb_present: bool,
    pub wireless_usb_present: bool,
    pub active_mode: ConnectionMode,
    pub battery_percent: Option<u8>,
    pub charge_state: Option<ChargeState>,
}

/// Build a 65-byte Corsair V2W output report frame:
/// `[0x00 (report_id), 0x02 (v2w_marker), endpoint, cmd, ...payload]` zero-padded.
pub fn build_v2w_packet(endpoint: u8, cmd: u8, payload: &[u8]) -> [u8; REPORT_LEN] {
    let mut pkt = [0u8; REPORT_LEN];
    pkt[0] = 0x00;
    pkt[1] = 0x02;
    pkt[2] = endpoint;
    pkt[3] = cmd;
    let copy_len = payload.len().min(REPORT_LEN - 4);
    pkt[4..4 + copy_len].copy_from_slice(&payload[..copy_len]);
    pkt
}

pub fn build_probe_packet() -> [u8; REPORT_LEN] {
    build_v2w_packet(EP_DIRECT, CMD_QUERY, &[OP_PROBE])
}

pub fn build_battery_query(endpoint: u8) -> [u8; REPORT_LEN] {
    build_v2w_packet(endpoint, CMD_QUERY, &[OP_BATTERY])
}

pub fn build_charge_query(endpoint: u8) -> [u8; REPORT_LEN] {
    build_v2w_packet(endpoint, CMD_QUERY, &[OP_CHARGE])
}

pub fn build_enter_software_mode(endpoint: u8) -> [u8; REPORT_LEN] {
    build_v2w_packet(endpoint, CMD_MODE, &[0x03, 0x00, 0x02])
}

pub fn build_heartbeat(endpoint: u8) -> [u8; REPORT_LEN] {
    build_v2w_packet(endpoint, CMD_QUERY, &[OP_HEARTBEAT])
}

pub fn build_release_software_mode(endpoint: u8) -> [u8; REPORT_LEN] {
    build_v2w_packet(endpoint, CMD_MODE, &[0x03, 0x00, 0x01])
}

pub fn is_valid_probe_reply(buf: &[u8]) -> bool {
    buf.len() >= 4
        && buf[0] == 0x01
        && matches_endpoint_byte(buf[1], EP_DIRECT)
        && buf[2] == CMD_QUERY
}

pub fn matches_endpoint_byte(reply_ep: u8, expected_ep: u8) -> bool {
    reply_ep == expected_ep || reply_ep == (expected_ep & 0x07)
}

pub fn parse_query_error_status(buf: &[u8], expected_ep: Option<u8>) -> Option<u8> {
    if buf.len() >= 4 && buf[0] == 0x01 && buf[2] == CMD_QUERY && buf[3] != 0x00 {
        if let Some(ep) = expected_ep {
            if !matches_endpoint_byte(buf[1], ep) {
                return None;
            }
        }
        return Some(buf[3]);
    }
    None
}

fn parse_u16_le_payload(buf: &[u8], opcode: u8, expected_ep: Option<u8>) -> Option<u16> {
    if buf.len() >= 6 && buf[0] == 0x01 && buf[2] == CMD_QUERY && buf[3] == 0x00 {
        if let Some(ep) = expected_ep {
            if !matches_endpoint_byte(buf[1], ep) {
                return None;
            }
        }
        return Some(u16::from_le_bytes([buf[4], buf[5]]));
    }

    if buf.len() >= 7
        && buf[0] == 0x03
        && buf[1] == 0x01
        && buf[2] == 0x01
        && buf[3] == opcode
    {
        return Some(u16::from_le_bytes([buf[5], buf[6]]));
    }

    None
}

/// Parse battery percentage (`0..=100`) from a V2W query reply or async notification.
/// Scale is `0..=1000` (`raw / 10` = percent). `0` and `> 1000` are rejected as stale garbage.
pub fn parse_battery_reply(buf: &[u8], expected_ep: Option<u8>) -> Option<u8> {
    let raw = parse_u16_le_payload(buf, OP_BATTERY, expected_ep)?;
    if raw == 0 || raw > 1000 {
        return None;
    }
    Some((raw / 10) as u8)
}

/// Parse charge state from a V2W query reply or async notification.
/// `1` = charging, `2` = discharging, `3` = charged.
pub fn parse_charge_reply(buf: &[u8], expected_ep: Option<u8>) -> Option<ChargeState> {
    let raw = parse_u16_le_payload(buf, OP_CHARGE, expected_ep)?;
    match raw {
        1 => Some(ChargeState::Charging),
        2 => Some(ChargeState::Discharging),
        3 => Some(ChargeState::Charged),
        _ => None,
    }
}

pub fn resolve_status(input: ResolutionInput) -> DeviceStatus {
    let ResolutionInput {
        wired_usb_present,
        wireless_usb_present,
        active_mode,
        battery_percent,
        charge_state,
    } = input;

    if !wired_usb_present
        && !wireless_usb_present
        && battery_percent.is_none()
        && charge_state.is_none()
    {
        return DeviceStatus::disconnected();
    }

    if charge_state.is_some() || battery_percent.is_some() {
        let mode = match active_mode {
            ConnectionMode::None => {
                if wired_usb_present {
                    ConnectionMode::Wired
                } else if wireless_usb_present {
                    ConnectionMode::Wireless
                } else {
                    ConnectionMode::None
                }
            }
            m => m,
        };

        let (state, charging) = match charge_state {
            Some(ChargeState::Charged) => (DeviceState::Charged, false),
            Some(ChargeState::Charging) => {
                if battery_percent == Some(100) {
                    (DeviceState::Charged, false)
                } else {
                    (DeviceState::Charging, true)
                }
            }
            Some(ChargeState::Discharging) => (DeviceState::Discharging, false),
            None => {
                if wired_usb_present {
                    if battery_percent == Some(100) {
                        (DeviceState::Charged, false)
                    } else {
                        (DeviceState::Charging, true)
                    }
                } else {
                    (DeviceState::Discharging, false)
                }
            }
        };

        return DeviceStatus {
            state,
            percent: battery_percent,
            charging,
            mode,
            wired_usb_present,
        };
    }

    if wired_usb_present {
        return DeviceStatus {
            state: DeviceState::Charging,
            percent: None,
            charging: true,
            mode: ConnectionMode::Wired,
            wired_usb_present: true,
        };
    }

    if wireless_usb_present {
        return DeviceStatus {
            state: DeviceState::OffOrSleeping,
            percent: None,
            charging: false,
            mode: ConnectionMode::Wireless,
            wired_usb_present: false,
        };
    }

    DeviceStatus::disconnected()
}

pub fn format_hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packet_construction_exact_65_bytes() {
        let probe = build_probe_packet();
        assert_eq!(probe.len(), 65);
        assert_eq!(&probe[..5], &[0x00, 0x02, 0x08, 0x02, 0x13]);
        assert!(probe[5..].iter().all(|&b| b == 0));

        let bat = build_battery_query(EP_HEADSET);
        assert_eq!(&bat[..5], &[0x00, 0x02, 0x09, 0x02, 0x0f]);
        assert!(bat[5..].iter().all(|&b| b == 0));

        let chg = build_charge_query(EP_DIRECT);
        assert_eq!(&chg[..5], &[0x00, 0x02, 0x08, 0x02, 0x10]);
        assert!(chg[5..].iter().all(|&b| b == 0));

        let enter = build_enter_software_mode(EP_HEADSET);
        assert_eq!(&enter[..7], &[0x00, 0x02, 0x09, 0x01, 0x03, 0x00, 0x02]);
        assert!(enter[7..].iter().all(|&b| b == 0));

        let hb = build_heartbeat(EP_HEADSET);
        assert_eq!(&hb[..5], &[0x00, 0x02, 0x09, 0x02, 0x12]);

        let release = build_release_software_mode(EP_HEADSET);
        assert_eq!(&release[..7], &[0x00, 0x02, 0x09, 0x01, 0x03, 0x00, 0x01]);
    }

    #[test]
    fn parse_battery_query_and_reject_garbage() {
        // 820 -> 82%
        let mut buf = [0u8; 64];
        buf[0] = 0x01;
        buf[1] = EP_HEADSET;
        buf[2] = CMD_QUERY;
        buf[3] = 0x00;
        buf[4..6].copy_from_slice(&820u16.to_le_bytes());
        assert_eq!(parse_battery_reply(&buf, Some(EP_HEADSET)), Some(82));
        assert_eq!(parse_battery_reply(&buf, Some(EP_DIRECT)), None);
        assert_eq!(parse_battery_reply(&buf, None), Some(82));

        // 1000 -> 100%
        buf[4..6].copy_from_slice(&1000u16.to_le_bytes());
        assert_eq!(parse_battery_reply(&buf, Some(EP_HEADSET)), Some(100));

        // Stale wake garbage: 0, 1001, 0xFFFF
        for bad in [0u16, 1001u16, 0xFFFFu16] {
            buf[4..6].copy_from_slice(&bad.to_le_bytes());
            assert_eq!(parse_battery_reply(&buf, Some(EP_HEADSET)), None);
        }
    }

    #[test]
    fn parse_slipstream_captured_frames_and_reject_mode_acks_and_errors() {
        // Captured Slipstream battery reply: 01 01 02 00 7c 01 -> 380 -> 38%
        let bat_reply = [0x01, 0x01, 0x02, 0x00, 0x7c, 0x01];
        assert_eq!(parse_battery_reply(&bat_reply, Some(EP_HEADSET)), Some(38));
        assert_eq!(parse_battery_reply(&bat_reply, Some(EP_DIRECT)), None);

        // Captured Slipstream charge reply: 01 01 02 00 02 00 -> Discharging
        let chg_reply = [0x01, 0x01, 0x02, 0x00, 0x02, 0x00];
        assert_eq!(
            parse_charge_reply(&chg_reply, Some(EP_HEADSET)),
            Some(ChargeState::Discharging)
        );

        // Direct endpoint (0x08 & 0x07 == 0x00): 01 00 02 00 01 00 -> Charging
        let direct_chg = [0x01, 0x00, 0x02, 0x00, 0x01, 0x00];
        assert_eq!(
            parse_charge_reply(&direct_chg, Some(EP_DIRECT)),
            Some(ChargeState::Charging)
        );

        // CMD_MODE ack must never be misparsed as battery or charge
        let mode_ack = [0x01, 0x01, 0x01, 0x00, 0x02, 0x00];
        assert_eq!(parse_battery_reply(&mode_ack, Some(EP_HEADSET)), None);
        assert_eq!(parse_charge_reply(&mode_ack, Some(EP_HEADSET)), None);
        assert_eq!(parse_query_error_status(&mode_ack, Some(EP_HEADSET)), None);

        // Non-zero status byte must be rejected and reported by parse_query_error_status
        let err_reply = [0x01, 0x01, 0x02, 0x03, 0x7c, 0x01];
        assert_eq!(parse_battery_reply(&err_reply, Some(EP_HEADSET)), None);
        assert_eq!(parse_charge_reply(&err_reply, Some(EP_HEADSET)), None);
        assert_eq!(
            parse_query_error_status(&err_reply, Some(EP_HEADSET)),
            Some(0x03)
        );
    }

    #[test]
    fn probe_reply_validation() {
        // Valid direct probe replies: 0x00 (EP_DIRECT & 0x07) and 0x08 (EP_DIRECT)
        assert!(is_valid_probe_reply(&[0x01, 0x00, CMD_QUERY, 0x00, 0x05]));
        assert!(is_valid_probe_reply(&[0x01, EP_DIRECT, CMD_QUERY, 0x00]));

        // Wrong endpoint (0x01 / EP_HEADSET)
        assert!(!is_valid_probe_reply(&[0x01, 0x01, CMD_QUERY, 0x00]));
        assert!(!is_valid_probe_reply(&[0x01, EP_HEADSET, CMD_QUERY, 0x00]));

        // Wrong command (CMD_MODE)
        assert!(!is_valid_probe_reply(&[0x01, 0x00, CMD_MODE, 0x00]));

        // Async report (0x03)
        assert!(!is_valid_probe_reply(&[0x03, 0x00, CMD_QUERY, 0x00]));

        // Truncated
        assert!(!is_valid_probe_reply(&[0x01, 0x00, CMD_QUERY]));
        assert!(!is_valid_probe_reply(&[]));
    }

    #[test]
    fn parse_0a62_direct_usb_frames() {
        // Captured 0x0a62 battery reply: 01 00 02 00 cc 01 -> 460 -> 46%
        let bat_reply = [0x01, 0x00, 0x02, 0x00, 0xcc, 0x01];
        assert_eq!(parse_battery_reply(&bat_reply, Some(EP_DIRECT)), Some(46));
        assert_eq!(parse_battery_reply(&bat_reply, Some(EP_HEADSET)), None);

        // Captured 0x0a62 charge reply: 01 00 02 00 01 00 -> Charging
        let chg_reply = [0x01, 0x00, 0x02, 0x00, 0x01, 0x00];
        assert_eq!(
            parse_charge_reply(&chg_reply, Some(EP_DIRECT)),
            Some(ChargeState::Charging)
        );

        let status = resolve_status(ResolutionInput {
            wired_usb_present: true,
            wireless_usb_present: true,
            active_mode: ConnectionMode::Wired,
            battery_percent: parse_battery_reply(&bat_reply, Some(EP_DIRECT)),
            charge_state: parse_charge_reply(&chg_reply, Some(EP_DIRECT)),
        });
        assert_eq!(status.state, DeviceState::Charging);
        assert_eq!(status.percent, Some(46));
        assert!(status.charging);
        assert_eq!(status.mode, ConnectionMode::Wired);
        assert!(status.wired_usb_present);
    }

    #[test]
    fn parse_async_notifications() {
        // Battery async notification: 0x03 0x01 0x01 0x0f <pad> <le16>
        let mut bat_async = [0u8; 64];
        bat_async[0..4].copy_from_slice(&[0x03, 0x01, 0x01, OP_BATTERY]);
        bat_async[5..7].copy_from_slice(&650u16.to_le_bytes());
        assert_eq!(parse_battery_reply(&bat_async, Some(EP_HEADSET)), Some(65));

        // Charge async notification: 0x03 0x01 0x01 0x10 <pad> <le16>
        let mut chg_async = [0u8; 64];
        chg_async[0..4].copy_from_slice(&[0x03, 0x01, 0x01, OP_CHARGE]);
        chg_async[5..7].copy_from_slice(&1u16.to_le_bytes());
        assert_eq!(
            parse_charge_reply(&chg_async, Some(EP_HEADSET)),
            Some(ChargeState::Charging)
        );
    }

    #[test]
    fn parse_charge_variants_and_reject_truncated_or_unrelated() {
        let mut buf = [0u8; 64];
        buf[0] = 0x01;
        buf[1] = EP_DIRECT;
        buf[2] = CMD_QUERY;
        buf[3] = 0x00;

        buf[4..6].copy_from_slice(&1u16.to_le_bytes());
        assert_eq!(
            parse_charge_reply(&buf, Some(EP_DIRECT)),
            Some(ChargeState::Charging)
        );

        buf[4..6].copy_from_slice(&2u16.to_le_bytes());
        assert_eq!(
            parse_charge_reply(&buf, Some(EP_DIRECT)),
            Some(ChargeState::Discharging)
        );

        buf[4..6].copy_from_slice(&3u16.to_le_bytes());
        assert_eq!(
            parse_charge_reply(&buf, Some(EP_DIRECT)),
            Some(ChargeState::Charged)
        );

        buf[4..6].copy_from_slice(&0u16.to_le_bytes());
        assert_eq!(parse_charge_reply(&buf, Some(EP_DIRECT)), None);

        // Truncated & empty
        assert_eq!(parse_battery_reply(&[], None), None);
        assert_eq!(parse_battery_reply(&[0x01, 0x09, 0x00, 0x00, 0x20], None), None);
        assert_eq!(parse_charge_reply(&[0x01, 0x08, 0x00], None), None);

        // Unrelated header / async opcode
        let unrelated = [0x03, 0x01, 0x01, OP_HEARTBEAT, 0x00, 0x01, 0x00];
        assert_eq!(parse_battery_reply(&unrelated, None), None);
        assert_eq!(parse_charge_reply(&unrelated, None), None);
    }

    #[test]
    fn resolve_discharging_usb_charging_and_wall_charger() {
        // Wireless discharging
        let s = resolve_status(ResolutionInput {
            wired_usb_present: false,
            wireless_usb_present: true,
            active_mode: ConnectionMode::Wireless,
            battery_percent: Some(74),
            charge_state: Some(ChargeState::Discharging),
        });
        assert_eq!(s.state, DeviceState::Discharging);
        assert_eq!(s.percent, Some(74));
        assert!(!s.charging);
        assert_eq!(s.mode, ConnectionMode::Wireless);
        assert!(!s.wired_usb_present);

        // USB charging
        let s = resolve_status(ResolutionInput {
            wired_usb_present: true,
            wireless_usb_present: true,
            active_mode: ConnectionMode::Wired,
            battery_percent: Some(55),
            charge_state: Some(ChargeState::Charging),
        });
        assert_eq!(s.state, DeviceState::Charging);
        assert_eq!(s.percent, Some(55));
        assert!(s.charging);
        assert_eq!(s.mode, ConnectionMode::Wired);
        assert!(s.wired_usb_present);

        // Wall charger / power bank (wireless mode, wired_usb_present == false, charge == Charging)
        let s = resolve_status(ResolutionInput {
            wired_usb_present: false,
            wireless_usb_present: true,
            active_mode: ConnectionMode::Wireless,
            battery_percent: Some(61),
            charge_state: Some(ChargeState::Charging),
        });
        assert_eq!(s.state, DeviceState::Charging);
        assert_eq!(s.percent, Some(61));
        assert!(s.charging);
        assert_eq!(s.mode, ConnectionMode::Wireless);
        assert!(!s.wired_usb_present);
    }

    #[test]
    fn resolve_charged_promotion_and_explicit_discharging() {
        // 100% + Charging -> Charged
        let s = resolve_status(ResolutionInput {
            wired_usb_present: true,
            wireless_usb_present: true,
            active_mode: ConnectionMode::Wired,
            battery_percent: Some(100),
            charge_state: Some(ChargeState::Charging),
        });
        assert_eq!(s.state, DeviceState::Charged);
        assert_eq!(s.percent, Some(100));
        assert!(!s.charging);

        // Explicit opcode 3 -> Charged even at 99%
        let s = resolve_status(ResolutionInput {
            wired_usb_present: false,
            wireless_usb_present: true,
            active_mode: ConnectionMode::Wireless,
            battery_percent: Some(99),
            charge_state: Some(ChargeState::Charged),
        });
        assert_eq!(s.state, DeviceState::Charged);
        assert!(!s.charging);

        // Explicit discharging respected even when wired_usb_present is true
        let s = resolve_status(ResolutionInput {
            wired_usb_present: true,
            wireless_usb_present: true,
            active_mode: ConnectionMode::Wireless,
            battery_percent: Some(80),
            charge_state: Some(ChargeState::Discharging),
        });
        assert_eq!(s.state, DeviceState::Discharging);
        assert!(!s.charging);
    }

    #[test]
    fn resolve_off_wired_fallback_and_disconnected() {
        // Wireless off or sleeping
        let s = resolve_status(ResolutionInput {
            wired_usb_present: false,
            wireless_usb_present: true,
            active_mode: ConnectionMode::Wireless,
            battery_percent: None,
            charge_state: None,
        });
        assert_eq!(s.state, DeviceState::OffOrSleeping);
        assert_eq!(s.percent, None);
        assert!(!s.charging);
        assert_eq!(s.mode, ConnectionMode::Wireless);

        // Wired present without numeric reply
        let s = resolve_status(ResolutionInput {
            wired_usb_present: true,
            wireless_usb_present: true,
            active_mode: ConnectionMode::None,
            battery_percent: None,
            charge_state: None,
        });
        assert_eq!(s.state, DeviceState::Charging);
        assert_eq!(s.percent, None);
        assert!(s.charging);
        assert_eq!(s.mode, ConnectionMode::Wired);
        assert!(s.wired_usb_present);

        // Completely disconnected
        let s = resolve_status(ResolutionInput {
            wired_usb_present: false,
            wireless_usb_present: false,
            active_mode: ConnectionMode::None,
            battery_percent: None,
            charge_state: None,
        });
        assert_eq!(s, DeviceStatus::disconnected());
    }
}
