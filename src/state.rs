use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceState {
    Disconnected,
    OffOrSleeping,
    Discharging,
    Charging,
    Charged,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionMode {
    None,
    Wireless,
    Wired,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DeviceStatus {
    pub state: DeviceState,
    pub percent: Option<u8>,
    pub charging: bool,
    pub mode: ConnectionMode,
    pub wired_usb_present: bool,
}

impl DeviceStatus {
    pub fn disconnected() -> Self {
        Self {
            state: DeviceState::Disconnected,
            percent: None,
            charging: false,
            mode: ConnectionMode::None,
            wired_usb_present: false,
        }
    }
}
