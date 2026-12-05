# Architecture decision record index

**Status:** Proposed / recommended decision

**Date:** 2026-12-03

These records capture recommended decisions for the proposed framework. They are not a historical claim that an implementation team has accepted or shipped these choices. Each record states its context, recommendation, alternatives, consequences, verification and revisit trigger. The corresponding RFCs describe the broader design and rollout requirements.

## Decisions

| Record | Recommended decision | Related RFCs |
| --- | --- | --- |
| [ADR-001](ADR-001.md) | Rust core, Python data workers, and TypeScript interface | [RFC-001](../rfcs/RFC-001.md), [RFC-004](../rfcs/RFC-004.md), [RFC-008](../rfcs/RFC-008.md) |
| [ADR-002](ADR-002.md) | Pinned llama.cpp behind an external-process adapter | [RFC-002](../rfcs/RFC-002.md), [RFC-005](../rfcs/RFC-005.md), [RFC-008](../rfcs/RFC-008.md) |
| [ADR-003](ADR-003.md) | Local-only inference with explicit off-device egress | [RFC-002](../rfcs/RFC-002.md), [RFC-005](../rfcs/RFC-005.md), [RFC-007](../rfcs/RFC-007.md) |
| [ADR-004](ADR-004.md) | SQLite WAL with one bounded local writer | [RFC-001](../rfcs/RFC-001.md), [RFC-003](../rfcs/RFC-003.md) |
| [ADR-005](ADR-005.md) | Static typed DAGs with bounded agent subloops | [RFC-001](../rfcs/RFC-001.md), [RFC-006](../rfcs/RFC-006.md) |
| [ADR-006](ADR-006.md) | Per-agent model profiles with a global memory-aware pool | [RFC-002](../rfcs/RFC-002.md), [RFC-006](../rfcs/RFC-006.md), [RFC-008](../rfcs/RFC-008.md) |
| [ADR-007](ADR-007.md) | Typed tools and declarative calculations | [RFC-001](../rfcs/RFC-001.md), [RFC-004](../rfcs/RFC-004.md), [RFC-005](../rfcs/RFC-005.md) |
| [ADR-008](ADR-008.md) | Immutable artifacts with explicit provenance | [RFC-003](../rfcs/RFC-003.md), [RFC-004](../rfcs/RFC-004.md), [RFC-006](../rfcs/RFC-006.md) |
| [ADR-009](ADR-009.md) | Exact numerics and restricted spreadsheet formula support | [RFC-004](../rfcs/RFC-004.md), [RFC-006](../rfcs/RFC-006.md) |
| [ADR-010](ADR-010.md) | Durable email outbox and logical-operation approval | [RFC-003](../rfcs/RFC-003.md), [RFC-005](../rfcs/RFC-005.md), [RFC-007](../rfcs/RFC-007.md) |
| [ADR-011](ADR-011.md) | Pre-provisioned containment and authenticated localhost access | [RFC-005](../rfcs/RFC-005.md), [RFC-007](../rfcs/RFC-007.md), [RFC-008](../rfcs/RFC-008.md) |
| [ADR-012](ADR-012.md) | Docker Compose, local browser UI, and a required thin launcher | [RFC-002](../rfcs/RFC-002.md), [RFC-005](../rfcs/RFC-005.md), [RFC-008](../rfcs/RFC-008.md) |
| [ADR-013](ADR-013.md) | Separate conventional tests, model evaluations, coverage, and hardware evidence | [RFC-001](../rfcs/RFC-001.md), [RFC-002](../rfcs/RFC-002.md), [RFC-004](../rfcs/RFC-004.md), [RFC-008](../rfcs/RFC-008.md) |
| [ADR-014](ADR-014.md) | Curated model catalog and explainable automatic selection | [RFC-002](../rfcs/RFC-002.md), [RFC-006](../rfcs/RFC-006.md), [RFC-008](../rfcs/RFC-008.md) |
| [ADR-015](ADR-015.md) | Typed OOUU source and graph editing | [RFC-006](../rfcs/RFC-006.md) |
| [ADR-016](ADR-016.md) | Saved spending column choices | [RFC-004](../rfcs/RFC-004.md) |
| [ADR-017](ADR-017.md) | Review status belongs to a run | [RFC-003](../rfcs/RFC-003.md) |
| [ADR-018](ADR-018.md) | Verify Linux release archives before installation | [RFC-008](../rfcs/RFC-008.md) |
| [ADR-019](ADR-019.md) | Bundled time-zone data for saved schedules | [RFC-003](../rfcs/RFC-003.md) |

## How to maintain these records

Implementation review should confirm assumptions and attach spike/test evidence before changing a decision's status. When a choice changes, add a superseding record and retain the rationale and compatibility consequences of the previous one. A status change records an actual decision date and revision; it does not retroactively turn this proposal date into an acceptance date.

Keep decisions consistent with the [architecture](../ARCHITECTURE.md), [model strategy](../MODEL_STRATEGY.md), [protocols](../PROTOCOLS.md), [RFC index](../rfcs/README.md), and [engineering guidelines](../engineering/LANGUAGE_GUIDELINES.md). The [source index](../SOURCES.md) records upstream evidence. Performance budgets, coverage targets, model fit and platform support remain proposals until the specified tests establish them.

The initial set contains exactly fourteen ADRs. Additional decisions should receive new identifiers; do not overload these records with unrelated policy.
