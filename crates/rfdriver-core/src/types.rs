use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BroadcastSystem {
    Terrestrial,
    Bs,
    Cs,
    Bs4k,
    Bs8k,
    Catv,
    Radio,
    DataOnly,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Purpose {
    Viewing,
    Recording,
}

/// Capability / constraint declaration made by the side that directly
/// manages the tuner (plugin DLL declares it; settings may override).
/// DESIGN Q57-Q65.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Capability {
    pub systems: Vec<BroadcastSystem>,
    /// How many simultaneous uses this tuner supports (Q62).
    pub simultaneous_uses: u32,
    /// Built-in card reader present (Q63). The reader is exposed to the
    /// frontend; card processing itself is frontend-side (Q64/Q65).
    pub has_card_reader: bool,
    /// Free-form constraint notes, e.g. "terrestrial unavailable while BS in use".
    #[serde(default)]
    pub constraints: Vec<String>,
}

impl Default for Capability {
    fn default() -> Self {
        Self {
            systems: vec![BroadcastSystem::Terrestrial],
            simultaneous_uses: 1,
            has_card_reader: false,
            constraints: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TunerInfo {
    /// Unique, device-specific ID (Q31), auto-assigned and saved (Q32).
    pub id: String,
    /// Display name; user-renamable (Q183).
    pub name: String,
    pub capability: Capability,
    pub in_use: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_frequency_hz: Option<u64>,
    /// Optional use restriction: viewing-only / recording-only / unrestricted (Q184).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restricted_purpose: Option<Purpose>,
    /// Optional restriction of systems actually used (Q185).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub used_systems: Vec<BroadcastSystem>,
    pub enabled: bool,
}

impl TunerInfo {
    pub fn supports(&self, system: BroadcastSystem) -> bool {
        if !self.capability.systems.contains(&system) {
            return false;
        }
        self.used_systems.is_empty() || self.used_systems.contains(&system)
    }
}

/// Signal level and lock state, sent every second (Q7/Q29/Q44).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SignalStatus {
    pub tuner_id: String,
    pub locked: bool,
    /// C/N in dB when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cn_db: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level_percent: Option<u32>,
}
