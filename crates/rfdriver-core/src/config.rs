use crate::error::{ErrorCode, RfError, RfResult, Stage};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Human-touched settings (ini, beside the executable; Q9/Q41).
/// Changes take effect on restart (Q42).
#[derive(Debug, Clone, PartialEq)]
pub struct IniConfig {
    pub control_port: u16,
    pub ts_port: u16,
    pub bind_address: String,
    pub lock_timeout_ms: u64,
    pub log_to_file: bool,
    pub log_max_bytes: u64,
    pub auto_restart_tuner: bool,
    pub release_delay_ms: u64,
    pub default_priority: i32,
    pub recording_priority: i32,
    pub lnb_power: bool,
    pub booster_power: bool,
    pub tuner_ids: BTreeMap<String, String>,
    pub extra: BTreeMap<String, String>,
}

impl Default for IniConfig {
    fn default() -> Self {
        Self {
            control_port: 40772,
            ts_port: 40773,
            bind_address: "127.0.0.1".into(),
            lock_timeout_ms: 5000,
            log_to_file: true,
            log_max_bytes: 10 * 1024 * 1024,
            auto_restart_tuner: true,
            release_delay_ms: 0,
            default_priority: 0,
            recording_priority: 10,
            lnb_power: false,
            booster_power: false,
            tuner_ids: BTreeMap::new(),
            extra: BTreeMap::new(),
        }
    }
}

fn parse_bool(v: &str) -> Option<bool> {
    match v.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Some(true),
        "0" | "false" | "no" | "off" => Some(false),
        _ => None,
    }
}

impl IniConfig {
    pub fn parse(text: &str) -> RfResult<Self> {
        let mut cfg = Self::default();
        let mut section = String::new();
        for (lineno, raw) in text.lines().enumerate() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') {
                section = line[1..line.len() - 1].trim().to_ascii_lowercase();
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                return Err(RfError::new(
                    Stage::Config,
                    ErrorCode::CONFIG_INVALID,
                    format!("ini line {} has no '='", lineno + 1),
                ));
            };
            let key = key.trim().to_ascii_lowercase();
            let value = value.trim().to_string();
            let bad = |what: &str| {
                RfError::new(
                    Stage::Config,
                    ErrorCode::CONFIG_INVALID,
                    format!("ini line {}: invalid {what}: {value}", lineno + 1),
                )
            };
            match (section.as_str(), key.as_str()) {
                (_, "controlport") => cfg.control_port = value.parse().map_err(|_| bad("port"))?,
                (_, "tsport") => cfg.ts_port = value.parse().map_err(|_| bad("port"))?,
                (_, "bindaddress") => cfg.bind_address = value,
                (_, "locktimeoutms") => {
                    cfg.lock_timeout_ms = value.parse().map_err(|_| bad("number"))?
                }
                (_, "logtofile") => cfg.log_to_file = parse_bool(&value).ok_or_else(|| bad("bool"))?,
                (_, "logmaxbytes") => cfg.log_max_bytes = value.parse().map_err(|_| bad("number"))?,
                (_, "autorestarttuner") => {
                    cfg.auto_restart_tuner = parse_bool(&value).ok_or_else(|| bad("bool"))?
                }
                (_, "releasedelayms") => {
                    cfg.release_delay_ms = value.parse().map_err(|_| bad("number"))?
                }
                (_, "defaultpriority") => {
                    cfg.default_priority = value.parse().map_err(|_| bad("number"))?
                }
                (_, "recordingpriority") => {
                    cfg.recording_priority = value.parse().map_err(|_| bad("number"))?
                }
                (_, "lnbpower") => cfg.lnb_power = parse_bool(&value).ok_or_else(|| bad("bool"))?,
                (_, "boosterpower") => {
                    cfg.booster_power = parse_bool(&value).ok_or_else(|| bad("bool"))?
                }
                ("tuners", _) => {
                    cfg.tuner_ids.insert(key, value);
                }
                _ => {
                    cfg.extra.insert(format!("{section}.{key}"), value);
                }
            }
        }
        if cfg.control_port != 0 && cfg.control_port == cfg.ts_port {
            return Err(RfError::new(
                Stage::Config,
                ErrorCode::CONFIG_INVALID,
                "control and TS ports must differ (separate connections)",
            ));
        }
        Ok(cfg)
    }

    pub fn to_ini(&self) -> String {
        let mut s = String::new();
        s.push_str("[RFDriver]\n");
        s.push_str(&format!("ControlPort={}\n", self.control_port));
        s.push_str(&format!("TsPort={}\n", self.ts_port));
        s.push_str(&format!("BindAddress={}\n", self.bind_address));
        s.push_str(&format!("LockTimeoutMs={}\n", self.lock_timeout_ms));
        s.push_str(&format!("LogToFile={}\n", u8::from(self.log_to_file)));
        s.push_str(&format!("LogMaxBytes={}\n", self.log_max_bytes));
        s.push_str(&format!("AutoRestartTuner={}\n", u8::from(self.auto_restart_tuner)));
        s.push_str(&format!("ReleaseDelayMs={}\n", self.release_delay_ms));
        s.push_str(&format!("DefaultPriority={}\n", self.default_priority));
        s.push_str(&format!("RecordingPriority={}\n", self.recording_priority));
        s.push_str(&format!("LnbPower={}\n", u8::from(self.lnb_power)));
        s.push_str(&format!("BoosterPower={}\n", u8::from(self.booster_power)));
        if !self.tuner_ids.is_empty() {
            s.push_str("\n[Tuners]\n");
            for (k, v) in &self.tuner_ids {
                s.push_str(&format!("{k}={v}\n"));
            }
        }
        s
    }
}

/// Internal details not touched by hand (JSON; Q9).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct InternalConfig {
    #[serde(default)]
    pub signal_interval_ms: u64,
    #[serde(default)]
    pub arbiter_restart: bool,
    #[serde(default)]
    pub extra: BTreeMap<String, serde_json::Value>,
}

impl InternalConfig {
    pub fn normalized(mut self) -> Self {
        if self.signal_interval_ms == 0 {
            self.signal_interval_ms = 1000; // Q44: every second
        }
        self
    }
}

pub struct ConfigPaths {
    pub ini: PathBuf,
    pub json: PathBuf,
    pub token: PathBuf,
    pub log: PathBuf,
}

impl ConfigPaths {
    /// Beside the executable (Q41); `dir` is that folder.
    pub fn in_dir(dir: &Path) -> Self {
        Self {
            ini: dir.join("rfdriver.ini"),
            json: dir.join("rfdriver-internal.json"),
            token: dir.join("rfdriver-token.txt"),
            log: dir.join("rfdriver.log"),
        }
    }
}

pub fn load_ini(path: &Path) -> RfResult<IniConfig> {
    match std::fs::read_to_string(path) {
        Ok(text) => IniConfig::parse(&text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(IniConfig::default()),
        Err(e) => Err(RfError::new(Stage::Config, ErrorCode::CONFIG_IO, e.to_string())),
    }
}

pub fn load_internal(path: &Path) -> RfResult<InternalConfig> {
    match std::fs::read_to_string(path) {
        Ok(text) => {
            let cfg: InternalConfig = serde_json::from_str(&text).map_err(|e| {
                RfError::new(Stage::Config, ErrorCode::CONFIG_INVALID, e.to_string())
            })?;
            Ok(cfg.normalized())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            Ok(InternalConfig::default().normalized())
        }
        Err(e) => Err(RfError::new(Stage::Config, ErrorCode::CONFIG_IO, e.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ini_roundtrip_and_defaults() {
        let cfg = IniConfig::parse("[RFDriver]\nControlPort=1234\nTsPort=1235\nLnbPower=1\n[Tuners]\nmock1=tuner-abc\n").unwrap();
        assert_eq!(cfg.control_port, 1234);
        assert!(cfg.lnb_power);
        assert_eq!(cfg.tuner_ids["mock1"], "tuner-abc");
        let again = IniConfig::parse(&cfg.to_ini()).unwrap();
        assert_eq!(again.control_port, 1234);
        assert_eq!(again.tuner_ids["mock1"], "tuner-abc");
    }
    #[test]
    fn ini_rejects_same_port_and_garbage() {
        assert!(IniConfig::parse("ControlPort=1\nTsPort=1\n").is_err());
        assert!(IniConfig::parse("nonsense\n").is_err());
        assert!(IniConfig::parse("ControlPort=abc\n").is_err());
    }
    #[test]
    fn internal_defaults_signal_1s() {
        assert_eq!(InternalConfig::default().normalized().signal_interval_ms, 1000);
    }
}
