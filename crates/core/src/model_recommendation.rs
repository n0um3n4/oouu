//! Recommend a candidate for the pinned local CPU evaluation.

use serde::Serialize;

use crate::hardware::{HardwareObservations, VisibleCgroupMemory};
use crate::model_candidate::ModelCandidate;

// The highest observed child RSS per profile in the bilingual matrix. Add
// headroom for evaluation overhead. These are estimates, not admission limits.
const EVALUATION_HEADROOM_BYTES: u64 = 512 * 1024 * 1024;
const SMALL_WORKING_BYTES: u64 = 622_116 * 1024 + EVALUATION_HEADROOM_BYTES;
const REFERENCE_WORKING_BYTES: u64 = 1_828_080 * 1024 + EVALUATION_HEADROOM_BYTES;

#[derive(Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum EvaluationRecommendation<'a> {
    Recommended {
        candidate_id: &'a str,
        estimated_memory_bytes: u64,
    },
    Unavailable {
        reason: UnavailableReason,
    },
}

#[derive(Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UnavailableReason {
    UnsupportedPlatform,
    UnknownMemory,
    InsufficientMemory,
}

pub fn recommend_cpu_evaluation<'a>(
    hardware: &HardwareObservations,
    candidates: &'a [ModelCandidate; 2],
) -> EvaluationRecommendation<'a> {
    use EvaluationRecommendation::{Recommended, Unavailable};
    use UnavailableReason::{InsufficientMemory, UnknownMemory, UnsupportedPlatform};

    if (hardware.os, hardware.architecture) != ("linux", "x86_64") {
        return Unavailable {
            reason: UnsupportedPlatform,
        };
    }
    let Some(available) = hardware.memory.proc_available_bytes else {
        return Unavailable {
            reason: UnknownMemory,
        };
    };
    let headroom = match hardware.memory.visible_cgroup {
        VisibleCgroupMemory::Limited { headroom_bytes } => available.min(headroom_bytes),
        VisibleCgroupMemory::NoVisibleLimit => available,
        VisibleCgroupMemory::Unknown => {
            return Unavailable {
                reason: UnknownMemory,
            };
        }
    };

    // The reference candidate had the higher held-out score in both languages.
    let [small, reference] = candidates;
    for (candidate, estimated_memory_bytes) in [
        (reference, REFERENCE_WORKING_BYTES),
        (small, SMALL_WORKING_BYTES),
    ] {
        if headroom >= estimated_memory_bytes {
            return Recommended {
                candidate_id: candidate.id(),
                estimated_memory_bytes,
            };
        }
    }
    Unavailable {
        reason: InsufficientMemory,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hardware::MemoryObservations;
    use crate::model_candidate::evaluation_candidates;

    #[test]
    fn ranks_candidates_by_measured_quality_within_visible_headroom() {
        let candidates = evaluation_candidates().unwrap();
        for (host, cap, expected) in [
            (
                REFERENCE_WORKING_BYTES,
                REFERENCE_WORKING_BYTES + 1,
                Some(1),
            ),
            (
                REFERENCE_WORKING_BYTES + 1,
                REFERENCE_WORKING_BYTES - 1,
                Some(0),
            ),
            (SMALL_WORKING_BYTES, REFERENCE_WORKING_BYTES + 1, Some(0)),
            (REFERENCE_WORKING_BYTES + 1, SMALL_WORKING_BYTES - 1, None),
        ] {
            let hardware = HardwareObservations {
                os: "linux",
                architecture: "x86_64",
                memory: MemoryObservations {
                    proc_available_bytes: Some(host),
                    visible_cgroup: VisibleCgroupMemory::Limited {
                        headroom_bytes: cap,
                    },
                },
            };
            let recommendation = recommend_cpu_evaluation(&hardware, &candidates);
            match expected {
                Some(index) => assert_eq!(
                    recommendation,
                    EvaluationRecommendation::Recommended {
                        candidate_id: candidates[index].id(),
                        estimated_memory_bytes: [SMALL_WORKING_BYTES, REFERENCE_WORKING_BYTES]
                            [index],
                    },
                ),
                None => assert_eq!(
                    recommendation,
                    EvaluationRecommendation::Unavailable {
                        reason: UnavailableReason::InsufficientMemory
                    },
                ),
            }
        }
    }

    #[test]
    fn distinguishes_unknown_capability_from_an_observed_unlimited_cgroup() {
        let candidates = evaluation_candidates().unwrap();
        let mut hardware = HardwareObservations {
            os: "linux",
            architecture: "x86_64",
            memory: MemoryObservations {
                proc_available_bytes: Some(REFERENCE_WORKING_BYTES),
                visible_cgroup: VisibleCgroupMemory::NoVisibleLimit,
            },
        };
        assert!(matches!(
            recommend_cpu_evaluation(&hardware, &candidates),
            EvaluationRecommendation::Recommended { .. },
        ));
        hardware.memory.visible_cgroup = VisibleCgroupMemory::Unknown;
        let unknown = EvaluationRecommendation::Unavailable {
            reason: UnavailableReason::UnknownMemory,
        };
        assert_eq!(recommend_cpu_evaluation(&hardware, &candidates), unknown);
        hardware.memory.visible_cgroup = VisibleCgroupMemory::NoVisibleLimit;
        hardware.memory.proc_available_bytes = None;
        assert_eq!(recommend_cpu_evaluation(&hardware, &candidates), unknown);
        hardware.architecture = "aarch64";
        assert_eq!(
            recommend_cpu_evaluation(&hardware, &candidates),
            EvaluationRecommendation::Unavailable {
                reason: UnavailableReason::UnsupportedPlatform
            },
        );
    }
}
