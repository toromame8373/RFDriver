//! RFDriver executable body: mock tuner + control/TS servers.
//!
//! Foundation only. No real-tuner control, no card/decryption handling.
//! The driver outputs TS only; frontend and background recording process
//! are separate (not implemented here).

use rfdriver_core::arbiter::{allocate, AllocDecision, AllocRequest};
use rfdriver_core::config::{load_ini, load_internal, ConfigPaths, IniConfig};
use rfdriver_core::error::{ErrorCode, RfError, RfResult, Stage};
use rfdriver_core::log::Logger;
use rfdriver_core::protocol::{
    decode_request, encode_event, ControlEvent, ControlRequest, TsHello,
};
use rfdriver_core::token::{load_or_create_token, token_matches};
use rfdriver_core::types::{BroadcastSystem, Capability, Purpose, SignalStatus, TunerInfo};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const MOCK_TUNER_ID: &str = "mock-1";

pub fn mock_tuner() -> TunerInfo {
    TunerInfo {
        id: MOCK_TUNER_ID.into(),
        name: "Mock Tuner (no real device)".into(),
        capability: Capability {
            systems: vec![
                BroadcastSystem::Terrestrial,
                BroadcastSystem::Bs,
                BroadcastSystem::Cs,
            ],
            simultaneous_uses: 1,
            has_card_reader: false,
            constraints: vec!["mock: dummy TS only".into()],
        },
        in_use: false,
        current_frequency_hz: None,
        restricted_purpose: None,
        used_systems: Vec::new(),
        enabled: true,
    }
}

/// One dummy TS packet (188 bytes, null PID). Not real broadcast data.
pub fn mock_ts_packet(continuity: u8) -> [u8; 188] {
    let mut pkt = [0xFFu8; 188];
    pkt[0] = 0x47; // sync
    pkt[1] = 0x1F; // PID high bits (null packet 0x1FFF)
    pkt[2] = 0xFF;
    pkt[3] = 0x10 | (continuity & 0x0F); // payload only + continuity
    pkt
}

#[derive(Clone)]
#[allow(dead_code)] // frequency/purpose/priority kept for arbiter/preemption
struct Allocation {
    frequency_hz: u64,
    purpose: Purpose,
    priority: i32,
    refs: u32,
}

pub struct ServerState {
    pub config: IniConfig,
    pub token: String,
    pub logger: Logger,
    tuners: Mutex<Vec<TunerInfo>>,
    allocations: Mutex<HashMap<String, Allocation>>,
    power: Mutex<(bool, bool)>,
    signal_interval_ms: u64,
}

impl ServerState {
    pub fn new(dir: PathBuf) -> RfResult<Arc<Self>> {
        let paths = ConfigPaths::in_dir(&dir);
        let config = load_ini(&paths.ini)?;
        let internal = load_internal(&paths.json)?;
        let token = load_or_create_token(&paths.token)?;
        let logger = Logger::new(
            if config.log_to_file { Some(paths.log) } else { None },
            config.log_max_bytes,
        );
        let power = (config.lnb_power, config.booster_power);
        Ok(Arc::new(Self {
            config,
            token,
            logger,
            tuners: Mutex::new(vec![mock_tuner()]),
            allocations: Mutex::new(HashMap::new()),
            power: Mutex::new(power),
            signal_interval_ms: internal.signal_interval_ms,
        }))
    }

    pub fn tuners(&self) -> Vec<TunerInfo> {
        self.tuners.lock().unwrap().clone()
    }

    fn tune(
        &self,
        tuner_id: Option<String>,
        system: BroadcastSystem,
        frequency_hz: u64,
        bandwidth_hz: u64,
        purpose: Purpose,
        priority: Option<i32>,
    ) -> RfResult<(String, bool)> {
        if frequency_hz == 0 {
            return Err(RfError::new(
                Stage::Tune,
                ErrorCode::TUNE_INVALID_FREQUENCY,
                "frequency_hz must be > 0",
            ));
        }
        if bandwidth_hz == 0 {
            return Err(RfError::new(
                Stage::Tune,
                ErrorCode::TUNE_INVALID_BANDWIDTH,
                "bandwidth_hz must be > 0",
            ));
        }
        let priority = priority.unwrap_or(match purpose {
            Purpose::Recording => self.config.recording_priority,
            Purpose::Viewing => self.config.default_priority,
        });
        let req = AllocRequest { system, frequency_hz, purpose, priority };
        let mut tuners = self.tuners.lock().unwrap();
        // Explicit tuner: still go through capability/restriction checks.
        let candidates: Vec<TunerInfo> = match &tuner_id {
            Some(id) => {
                let found: Vec<_> = tuners.iter().filter(|t| &t.id == id).cloned().collect();
                if found.is_empty() {
                    return Err(RfError::new(
                        Stage::Open,
                        ErrorCode::TUNER_NOT_FOUND,
                        format!("tuner not found: {id}"),
                    ));
                }
                found
            }
            None => tuners.clone(),
        };
        match allocate(&candidates, &req) {
            AllocDecision::Assigned { tuner_id: id, shared } => {
                if let Some(t) = tuners.iter_mut().find(|t| t.id == id) {
                    t.in_use = true;
                    t.current_frequency_hz = Some(frequency_hz);
                }
                let mut allocs = self.allocations.lock().unwrap();
                let entry = allocs.entry(id.clone()).or_insert(Allocation {
                    frequency_hz,
                    purpose,
                    priority,
                    refs: 0,
                });
                entry.refs += 1;
                self.logger.info(&format!(
                    "tuned tuner={id} freq={frequency_hz} bw={bandwidth_hz} shared={shared}"
                ));
                Ok((id, shared))
            }
            AllocDecision::Unavailable => Err(RfError::new(
                Stage::Arbiter,
                ErrorCode::NO_TUNER_AVAILABLE,
                "no tuner available (busy, disabled, or system/purpose not usable)",
            )),
        }
    }

    fn release(&self, tuner_id: &str) -> RfResult<()> {
        let mut allocs = self.allocations.lock().unwrap();
        match allocs.get_mut(tuner_id) {
            Some(a) if a.refs > 1 => {
                a.refs -= 1;
                Ok(())
            }
            Some(_) => {
                allocs.remove(tuner_id);
                drop(allocs);
                let mut tuners = self.tuners.lock().unwrap();
                if let Some(t) = tuners.iter_mut().find(|t| t.id == tuner_id) {
                    t.in_use = false;
                    t.current_frequency_hz = None;
                }
                self.logger.info(&format!("released tuner={tuner_id}"));
                Ok(())
            }
            None => Err(RfError::new(
                Stage::Open,
                ErrorCode::TUNER_NOT_FOUND,
                format!("tuner not allocated: {tuner_id}"),
            )),
        }
    }

    fn signal(&self, tuner_id: &str) -> SignalStatus {
        let tuners = self.tuners.lock().unwrap();
        let locked = tuners
            .iter()
            .find(|t| t.id == tuner_id)
            .map(|t| t.in_use)
            .unwrap_or(false);
        SignalStatus {
            tuner_id: tuner_id.to_string(),
            locked,
            cn_db: if locked { Some(24.0) } else { None },
            level_percent: if locked { Some(80) } else { None },
        }
    }

    fn is_allocated(&self, tuner_id: &str) -> bool {
        self.allocations.lock().unwrap().contains_key(tuner_id)
    }
}

fn send_event(writer: &Arc<Mutex<TcpStream>>, event: &ControlEvent) -> bool {
    let mut stream = writer.lock().unwrap();
    writeln!(stream, "{}", encode_event(event)).is_ok() && stream.flush().is_ok()
}

fn handle_control(state: Arc<ServerState>, stream: TcpStream) {
    let peer = stream.peer_addr().map(|a| a.to_string()).unwrap_or_default();
    let writer = Arc::new(Mutex::new(match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    }));
    let mut reader = BufReader::new(stream);
    let mut authed = false;
    let mut signal_stop: Option<Arc<AtomicBool>> = None;

    loop {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        if line.trim().is_empty() {
            continue;
        }
        let request = match decode_request(&line) {
            Ok(r) => r,
            Err(e) => {
                send_event(
                    &writer,
                    &ControlEvent::Error {
                        error: RfError::new(
                            Stage::Internal,
                            ErrorCode::PROTOCOL_INVALID,
                            format!("invalid control JSON: {e}"),
                        ),
                    },
                );
                continue;
            }
        };
        if !authed {
            match request {
                ControlRequest::Auth { token } if token_matches(&state.token, &token) => {
                    authed = true;
                    state.logger.info(&format!("control auth ok peer={peer}"));
                    send_event(&writer, &ControlEvent::AuthOk);
                }
                ControlRequest::Auth { .. } => {
                    state.logger.warn(&format!("control auth failed peer={peer}"));
                    send_event(
                        &writer,
                        &ControlEvent::Error {
                            error: RfError::new(
                                Stage::Auth,
                                ErrorCode::AUTH_FAILED,
                                "token mismatch",
                            ),
                        },
                    );
                    break;
                }
                _ => {
                    send_event(
                        &writer,
                        &ControlEvent::Error {
                            error: RfError::new(
                                Stage::Auth,
                                ErrorCode::AUTH_REQUIRED,
                                "auth required first",
                            ),
                        },
                    );
                    break;
                }
            }
            continue;
        }
        match request {
            ControlRequest::Auth { .. } => {
                send_event(&writer, &ControlEvent::AuthOk);
            }
            ControlRequest::Ping => {
                send_event(&writer, &ControlEvent::Pong);
            }
            ControlRequest::ListTuners => {
                send_event(&writer, &ControlEvent::Tuners { tuners: state.tuners() });
            }
            ControlRequest::Tune { tuner_id, system, frequency_hz, bandwidth_hz, purpose, priority } => {
                match state.tune(tuner_id, system, frequency_hz, bandwidth_hz, purpose, priority) {
                    Ok((id, shared)) => {
                        send_event(&writer, &ControlEvent::Tuned { tuner_id: id.clone(), shared });
                        // Signal/lock every second while tuned (Q44).
                        if let Some(stop) = signal_stop.take() {
                            stop.store(true, Ordering::SeqCst);
                        }
                        let stop = Arc::new(AtomicBool::new(false));
                        signal_stop = Some(stop.clone());
                        let state2 = state.clone();
                        let writer2 = writer.clone();
                        std::thread::spawn(move || {
                            while !stop.load(Ordering::SeqCst) {
                                std::thread::sleep(Duration::from_millis(
                                    state2.signal_interval_ms.max(10),
                                ));
                                if stop.load(Ordering::SeqCst) {
                                    break;
                                }
                                let status = state2.signal(&id);
                                if !send_event(&writer2, &ControlEvent::Signal { status }) {
                                    break;
                                }
                            }
                        });
                    }
                    Err(error) => {
                        send_event(&writer, &ControlEvent::Error { error });
                    }
                }
            }
            ControlRequest::Release { tuner_id } => match state.release(&tuner_id) {
                Ok(()) => {
                    if let Some(stop) = signal_stop.take() {
                        stop.store(true, Ordering::SeqCst);
                    }
                    send_event(&writer, &ControlEvent::Released { tuner_id });
                }
                Err(error) => {
                    send_event(&writer, &ControlEvent::Error { error });
                }
            },
            ControlRequest::Status { tuner_id } => {
                let status = state.signal(&tuner_id);
                send_event(&writer, &ControlEvent::Signal { status });
            }
            ControlRequest::SetPower { lnb_power, booster_power } => {
                let mut power = state.power.lock().unwrap();
                if let Some(v) = lnb_power {
                    power.0 = v;
                }
                if let Some(v) = booster_power {
                    power.1 = v;
                }
                let event = ControlEvent::Power { lnb_power: power.0, booster_power: power.1 };
                drop(power);
                send_event(&writer, &event);
            }
        }
    }
    if let Some(stop) = signal_stop.take() {
        stop.store(true, Ordering::SeqCst);
    }
}

fn handle_ts(state: Arc<ServerState>, mut stream: TcpStream) {
    // First line: JSON hello (auth + tuner), then raw TS bytes only.
    let mut reader = BufReader::new(match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    });
    let mut line = String::new();
    if reader.read_line(&mut line).unwrap_or(0) == 0 {
        return;
    }
    let hello: TsHello = match serde_json::from_str(line.trim()) {
        Ok(h) => h,
        Err(_) => return,
    };
    if !token_matches(&state.token, &hello.token) {
        state.logger.warn("ts auth failed");
        return;
    }
    if !state.is_allocated(&hello.tuner_id) {
        let _ = writeln!(
            stream,
            "{}",
            encode_event(&ControlEvent::Error {
                error: RfError::new(
                    Stage::Stream,
                    ErrorCode::TUNER_BUSY,
                    "tuner is not tuned; tune on the control connection first",
                ),
            })
        );
        return;
    }
    state.logger.info(&format!("ts stream start tuner={}", hello.tuner_id));
    let mut continuity: u8 = 0;
    // Dummy TS until the client disconnects or the tuner is released.
    let mut probe = [0u8; 1];
    let _ = stream.set_read_timeout(Some(Duration::from_millis(1)));
    loop {
        if !state.is_allocated(&hello.tuner_id) {
            break;
        }
        // Detect client disconnect without blocking the stream.
        match reader.read(&mut probe) {
            Ok(0) => break,
            Ok(_) => {}
            Err(e)
                if e.kind() == std::io::ErrorKind::WouldBlock
                    || e.kind() == std::io::ErrorKind::TimedOut => {}
            Err(_) => break,
        }
        let pkt = mock_ts_packet(continuity);
        continuity = continuity.wrapping_add(1);
        if stream.write_all(&pkt).is_err() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    state.logger.info(&format!("ts stream end tuner={}", hello.tuner_id));
}

/// Bind both listeners. Returns actual ports (useful with port 0 in tests).
pub fn serve(state: Arc<ServerState>) -> RfResult<(u16, u16)> {
    let control = TcpListener::bind((state.config.bind_address.as_str(), state.config.control_port))
        .map_err(|e| RfError::new(Stage::Internal, ErrorCode::INTERNAL, e.to_string()))?;
    let ts = TcpListener::bind((state.config.bind_address.as_str(), state.config.ts_port))
        .map_err(|e| RfError::new(Stage::Internal, ErrorCode::INTERNAL, e.to_string()))?;
    let control_port = control.local_addr().map(|a| a.port()).unwrap_or(0);
    let ts_port = ts.local_addr().map(|a| a.port()).unwrap_or(0);
    state.logger.info(&format!(
        "rfdriver foundation serving control={control_port} ts={ts_port} (mock tuner only)"
    ));
    let state_ts = state.clone();
    std::thread::spawn(move || {
        for stream in ts.incoming() {
            if let Ok(stream) = stream {
                let state = state_ts.clone();
                std::thread::spawn(move || handle_ts(state, stream));
            }
        }
    });
    std::thread::spawn(move || {
        for stream in control.incoming() {
            if let Ok(stream) = stream {
                let state = state.clone();
                std::thread::spawn(move || handle_control(state, stream));
            }
        }
    });
    Ok((control_port, ts_port))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mock_packet_is_ts_shaped() {
        let pkt = mock_ts_packet(3);
        assert_eq!(pkt.len(), 188);
        assert_eq!(pkt[0], 0x47);
        assert_eq!(pkt[3] & 0x0F, 3);
    }
}
