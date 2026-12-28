use crate::error::{ErrorCode, RfError, RfResult, Stage};
use crate::types::{BroadcastSystem, Purpose, TunerInfo};

/// One allocation request judged by the arbiter process (Q11).
#[derive(Debug, Clone, PartialEq)]
pub struct AllocRequest {
    pub system: BroadcastSystem,
    pub frequency_hz: u64,
    pub purpose: Purpose,
    /// Higher wins. Default priority is the base; recording changes it (Q12).
    pub priority: i32,
}

#[derive(Debug, Clone, PartialEq)]
pub enum AllocDecision {
    /// Use this tuner; `shared` = same frequency already in use (Q37).
    Assigned { tuner_id: String, shared: bool },
    /// No tuner can serve this now; caller decides wait/reject by priority.
    Unavailable,
}

fn usable(tuner: &TunerInfo, req: &AllocRequest) -> bool {
    tuner.enabled
        && tuner.supports(req.system)
        && tuner.restricted_purpose.map_or(true, |p| p == req.purpose)
}

/// Pure priority/allocation logic for the arbiter.
///
/// Order: (1) share a tuner already on the same frequency, (2) a free
/// usable tuner (least capable first, so versatile tuners stay free),
/// (3) unavailable. Preemption of a lower-priority user is decided by
/// [`should_preempt`], not silently done here.
pub fn allocate(tuners: &[TunerInfo], req: &AllocRequest) -> AllocDecision {
    if let Some(t) = tuners.iter().find(|t| {
        usable(t, req) && t.in_use && t.current_frequency_hz == Some(req.frequency_hz)
    }) {
        return AllocDecision::Assigned { tuner_id: t.id.clone(), shared: true };
    }
    let mut free: Vec<&TunerInfo> =
        tuners.iter().filter(|t| usable(t, req) && !t.in_use).collect();
    free.sort_by_key(|t| t.capability.systems.len());
    match free.first() {
        Some(t) => AllocDecision::Assigned { tuner_id: t.id.clone(), shared: false },
        None => AllocDecision::Unavailable,
    }
}

/// Whether `incoming` may take a tuner from a current user (Q12/Q136).
pub fn should_preempt(incoming_priority: i32, current_priority: i32) -> bool {
    incoming_priority > current_priority
}

pub fn allocate_or_error(tuners: &[TunerInfo], req: &AllocRequest) -> RfResult<String> {
    match allocate(tuners, req) {
        AllocDecision::Assigned { tuner_id, .. } => Ok(tuner_id),
        AllocDecision::Unavailable => Err(RfError::new(
            Stage::Arbiter,
            ErrorCode::NO_TUNER_AVAILABLE,
            "no tuner available for this request",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::Capability;

    fn tuner(id: &str, systems: Vec<BroadcastSystem>, in_use: bool, freq: Option<u64>) -> TunerInfo {
        TunerInfo {
            id: id.into(),
            name: id.into(),
            capability: Capability { systems, ..Default::default() },
            in_use,
            current_frequency_hz: freq,
            restricted_purpose: None,
            used_systems: Vec::new(),
            enabled: true,
        }
    }

    #[test]
    fn shares_same_frequency() {
        let tuners = vec![tuner("a", vec![BroadcastSystem::Terrestrial], true, Some(473_000_000))];
        let req = AllocRequest {
            system: BroadcastSystem::Terrestrial,
            frequency_hz: 473_000_000,
            purpose: Purpose::Recording,
            priority: 10,
        };
        assert_eq!(
            allocate(&tuners, &req),
            AllocDecision::Assigned { tuner_id: "a".into(), shared: true }
        );
    }

    #[test]
    fn prefers_least_capable_free_tuner() {
        let tuners = vec![
            tuner("wide", vec![BroadcastSystem::Terrestrial, BroadcastSystem::Bs], false, None),
            tuner("narrow", vec![BroadcastSystem::Terrestrial], false, None),
        ];
        let req = AllocRequest {
            system: BroadcastSystem::Terrestrial,
            frequency_hz: 473_000_000,
            purpose: Purpose::Viewing,
            priority: 0,
        };
        assert_eq!(
            allocate(&tuners, &req),
            AllocDecision::Assigned { tuner_id: "narrow".into(), shared: false }
        );
    }

    #[test]
    fn respects_restriction_and_disabled() {
        let mut t = tuner("rec-only", vec![BroadcastSystem::Terrestrial], false, None);
        t.restricted_purpose = Some(Purpose::Recording);
        let viewing = AllocRequest {
            system: BroadcastSystem::Terrestrial,
            frequency_hz: 473_000_000,
            purpose: Purpose::Viewing,
            priority: 0,
        };
        assert_eq!(allocate(&[t.clone()], &viewing), AllocDecision::Unavailable);
        t.enabled = false;
        let recording = AllocRequest { purpose: Purpose::Recording, ..viewing };
        assert_eq!(allocate(&[t], &recording), AllocDecision::Unavailable);
    }

    #[test]
    fn preemption_needs_higher_priority() {
        assert!(should_preempt(10, 0));
        assert!(!should_preempt(0, 0));
        assert!(!should_preempt(0, 10));
    }
}
