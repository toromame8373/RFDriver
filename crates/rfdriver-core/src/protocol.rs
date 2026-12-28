use crate::error::RfError;
use crate::types::{BroadcastSystem, Purpose, SignalStatus, TunerInfo};
use serde::{Deserialize, Serialize};

/// Control channel: text (JSON), one message per line (Q26).
/// TS travels on a separate binary connection (Q27).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ControlRequest {
    Auth { token: String },
    ListTuners,
    Tune {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tuner_id: Option<String>,
        system: BroadcastSystem,
        frequency_hz: u64,
        bandwidth_hz: u64,
        purpose: Purpose,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        priority: Option<i32>,
    },
    Release { tuner_id: String },
    Status { tuner_id: String },
    /// LNB / booster power, settable from frontend GUI into ini (Q8/Q211/Q214).
    SetPower {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lnb_power: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        booster_power: Option<bool>,
    },
    Ping,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ControlEvent {
    AuthOk,
    Tuners { tuners: Vec<TunerInfo> },
    Tuned { tuner_id: String, shared: bool },
    Released { tuner_id: String },
    Signal { status: SignalStatus },
    Power { lnb_power: bool, booster_power: bool },
    Pong,
    Error { error: RfError },
}

pub fn encode_request(req: &ControlRequest) -> String {
    serde_json::to_string(req).expect("request serializes")
}
pub fn decode_request(line: &str) -> Result<ControlRequest, serde_json::Error> {
    serde_json::from_str(line.trim())
}
pub fn encode_event(ev: &ControlEvent) -> String {
    serde_json::to_string(ev).expect("event serializes")
}
pub fn decode_event(line: &str) -> Result<ControlEvent, serde_json::Error> {
    serde_json::from_str(line.trim())
}

/// First line on the TS connection: JSON auth + tuner, then raw TS bytes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TsHello {
    pub token: String,
    pub tuner_id: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn request_roundtrip_hz_units() {
        let req = ControlRequest::Tune {
            tuner_id: None,
            system: BroadcastSystem::Terrestrial,
            frequency_hz: 473_142_857,
            bandwidth_hz: 6_000_000,
            purpose: Purpose::Viewing,
            priority: None,
        };
        let line = encode_request(&req);
        assert!(line.contains("473142857"));
        assert_eq!(decode_request(&line).unwrap(), req);
    }
    #[test]
    fn event_roundtrip() {
        let ev = ControlEvent::Signal {
            status: SignalStatus {
                tuner_id: "mock-1".into(),
                locked: true,
                cn_db: Some(24.5),
                level_percent: Some(80),
            },
        };
        assert_eq!(decode_event(&encode_event(&ev)).unwrap(), ev);
    }
}
