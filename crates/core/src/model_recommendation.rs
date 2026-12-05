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
    InsufficientStorage,
}

pub struct EvaluationStorage {
    pub available_bytes: u64,
    pub cached_bytes: [u64; 2],
}

pub fn recommend_cpu_evaluation<'a>(
    hardware: &HardwareObservations,
    candidates: &'a [ModelCandidate; 2],
    storage: Option<EvaluationStorage>,
) -> EvaluationRecommendation<'a> {
    use EvaluationRecommendation::{Recommended, Unavailable};
    use UnavailableReason::{
        InsufficientMemory, InsufficientStorage, UnknownMemory, UnsupportedPlatform,
    };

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
    let mut reason = InsufficientMemory;
    for (index, estimated_memory_bytes) in [(1, REFERENCE_WORKING_BYTES), (0, SMALL_WORKING_BYTES)]
    {
        if headroom < estimated_memory_bytes {
            continue;
        }
        let candidate = &candidates[index];
        if storage.as_ref().is_some_and(|space| {
            candidate
                .size_bytes()
                .saturating_sub(space.cached_bytes[index])
                > space.available_bytes
        }) {
            reason = InsufficientStorage;
            continue;
        }
        return Recommended {
            candidate_id: candidate.id(),
            estimated_memory_bytes,
        };
    }
    Unavailable { reason }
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
            let recommendation = recommend_cpu_evaluation(&hardware, &candidates, None);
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
            recommend_cpu_evaluation(&hardware, &candidates, None),
            EvaluationRecommendation::Recommended { .. },
        ));
        hardware.memory.visible_cgroup = VisibleCgroupMemory::Unknown;
        let unknown = EvaluationRecommendation::Unavailable {
            reason: UnavailableReason::UnknownMemory,
        };
        assert_eq!(
            recommend_cpu_evaluation(&hardware, &candidates, None),
            unknown
        );
        hardware.memory.visible_cgroup = VisibleCgroupMemory::NoVisibleLimit;
        hardware.memory.proc_available_bytes = None;
        assert_eq!(
            recommend_cpu_evaluation(&hardware, &candidates, None),
            unknown
        );
        hardware.architecture = "aarch64";
        assert_eq!(
            recommend_cpu_evaluation(&hardware, &candidates, None),
            EvaluationRecommendation::Unavailable {
                reason: UnavailableReason::UnsupportedPlatform
            },
        );
    }

    #[test]
    fn fits_the_download_in_available_storage_with_credit_for_cached_bytes() {
        let candidates = evaluation_candidates().unwrap();
        let [small, reference] = candidates.each_ref().map(ModelCandidate::size_bytes);
        let hardware = HardwareObservations {
            os: "linux",
            architecture: "x86_64",
            memory: MemoryObservations {
                proc_available_bytes: Some(REFERENCE_WORKING_BYTES),
                visible_cgroup: VisibleCgroupMemory::NoVisibleLimit,
            },
        };
        for (available_bytes, cached_bytes, expected) in [
            (reference, [0, 0], Some(1)),
            (small, [0, 0], Some(0)),
            (small - 1, [0, 0], None),
            (small - 1, [1, 0], Some(0)),
            (0, [0, reference], Some(1)),
        ] {
            let recommendation = recommend_cpu_evaluation(
                &hardware,
                &candidates,
                Some(EvaluationStorage {
                    available_bytes,
                    cached_bytes,
                }),
            );
            match (recommendation, expected) {
                (EvaluationRecommendation::Recommended { candidate_id, .. }, Some(index)) => {
                    assert_eq!(candidate_id, candidates[index].id());
                }
                (
                    EvaluationRecommendation::Unavailable {
                        reason: UnavailableReason::InsufficientStorage,
                    },
                    None,
                ) => {}
                (actual, expected) => {
                    panic!("unexpected recommendation {actual:?}, expected index {expected:?}")
                }
            }
        }
    }
}
