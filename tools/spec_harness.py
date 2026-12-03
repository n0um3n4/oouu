"""Small, dependency-free executable examples of blueprint invariants.

These functions validate synthetic plans. They do not authorize users, isolate
processes, load models, access arbitrary workbooks, or send email.
"""

from __future__ import annotations

from collections import deque
from hashlib import sha256
import json
import re
from typing import Any


class SpecError(ValueError):
    """A proposed contract violates an invariant."""


_ID = re.compile(r"[a-z][a-z0-9_-]{0,63}\Z")
_AMOUNT = re.compile(r"-?(?:0|[1-9][0-9]*)(?:\.[0-9]+)?\Z")
_HASH = re.compile(r"[0-9a-f]{64}\Z")
_REVISION = re.compile(r"[0-9a-f]{40}\Z")
_MODEL_FILE = re.compile(r"[A-Za-z0-9][A-Za-z0-9._-]*\.gguf\Z")
_KINDS = {"tool", "agent", "approval", "connector"}
_INT64_MIN = -(2**63)
_INT64_MAX = 2**63 - 1


def _object(value: Any, label: str) -> dict[str, Any]:
    if not isinstance(value, dict):
        raise SpecError(f"{label} must be an object")
    return value


def _list(value: Any, label: str) -> list[Any]:
    if not isinstance(value, list):
        raise SpecError(f"{label} must be an array")
    return value


def _integer(value: Any, label: str, minimum: int = 0) -> int:
    if isinstance(value, bool) or not isinstance(value, int) or value < minimum:
        raise SpecError(f"{label} must be an integer >= {minimum}")
    return value


def _identifier(value: Any, label: str) -> str:
    if not isinstance(value, str) or not _ID.fullmatch(value):
        raise SpecError(f"{label} is not a valid identifier")
    return value


def canonical_digest(value: Any) -> str:
    """Hash JSON with a specified encoding; this is not an auth primitive.

    This Python JSON convention is for the fixtures only, not an assertion of
    RFC 8785 interoperability. Production cross-language canonicalization must
    be separately specified and tested.
    """
    payload = json.dumps(
        value, sort_keys=True, separators=(",", ":"), ensure_ascii=False,
        allow_nan=False,
    ).encode("utf-8")
    return sha256(payload).hexdigest()


def validate_workflow(value: Any) -> tuple[str, ...]:
    """Return a topological order for this fixture contract.

    An approval ancestor is a static lint only. Actual approval must bind the
    runtime operation, content, user, expiry, and policy, as described in RFC-007.
    """
    workflow = _object(value, "workflow")
    if type(workflow.get("schema_version")) is not int or workflow["schema_version"] != 1:
        raise SpecError("unsupported workflow schema_version")
    _identifier(workflow.get("id"), "workflow.id")
    if not isinstance(workflow.get("network_mode"), str) or workflow["network_mode"] not in {"strict_offline", "connectors_only"}:
        raise SpecError("unsupported network_mode")
    limits = _object(workflow.get("limits"), "limits")
    max_turns = _integer(limits.get("max_agent_turns"), "max_agent_turns", 1)
    timeout = _integer(limits.get("timeout_seconds"), "timeout_seconds", 1)
    if max_turns > 64 or timeout > 86400:
        raise SpecError("fixture execution limits exceeded")
    nodes = _list(workflow.get("nodes"), "nodes")
    if not 1 <= len(nodes) <= 128:
        raise SpecError("workflow must have 1..128 nodes")
    remaining_turns = max_turns
    indexed: dict[str, dict[str, Any]] = {}
    for raw in nodes:
        node = _object(raw, "node")
        node_id = _identifier(node.get("id"), "node.id")
        if node_id in indexed:
            raise SpecError("duplicate node id")
        if not isinstance(node.get("kind"), str) or node["kind"] not in _KINDS:
            raise SpecError("unsupported node kind")
        dependencies = _list(node.get("depends_on"), "depends_on")
        for dependency in dependencies:
            _identifier(dependency, "dependency")
        if len(set(dependencies)) != len(dependencies):
            raise SpecError("duplicate dependency")
        if node["kind"] == "agent":
            _identifier(node.get("role"), "agent.role")
            _identifier(node.get("model_profile"), "agent.model_profile")
            turns = _integer(node.get("max_turns"), "agent.max_turns", 1)
            remaining_turns -= turns
            if remaining_turns < 0:
                raise SpecError("combined agent turn limits exceed the run turn budget")
        if node["kind"] in {"tool", "connector"}:
            if not isinstance(node.get("tool"), str) or not node["tool"]:
                raise SpecError("tool id required")
        if node["kind"] == "connector":
            if workflow["network_mode"] == "strict_offline":
                raise SpecError("external connector forbidden in strict_offline")
            if node["tool"] != "email.send":
                raise SpecError("fixture supports only the email connector")
        if node.get("tool") == "email.send" and node["kind"] != "connector":
            raise SpecError("email.send must be an external connector")
        indexed[node_id] = node

    successors: dict[str, list[str]] = {key: [] for key in indexed}
    degrees = {key: len(node["depends_on"]) for key, node in indexed.items()}
    for node_id, node in indexed.items():
        for dependency in node["depends_on"]:
            if dependency not in indexed:
                raise SpecError("unknown dependency")
            successors[dependency].append(node_id)
    ready = deque(key for key, degree in degrees.items() if degree == 0)
    ordered: list[str] = []
    while ready:
        current = ready.popleft()
        ordered.append(current)
        for successor in successors[current]:
            degrees[successor] -= 1
            if degrees[successor] == 0:
                ready.append(successor)
    if len(ordered) != len(indexed):
        raise SpecError("dependency cycle")
    ancestors: dict[str, set[str]] = {}
    for current in ordered:
        ancestors[current] = set(indexed[current]["depends_on"])
        for dependency in indexed[current]["depends_on"]:
            ancestors[current].update(ancestors[dependency])
        if indexed[current]["kind"] == "connector":
            if not any(indexed[x]["kind"] == "approval" for x in ancestors[current]):
                raise SpecError("email connector requires an approval ancestor")
    return tuple(ordered)


def validate_model_manifest(value: Any, *, production: bool = False) -> None:
    """Validate a manifest fixture; production mode rejects synthetic entries."""
    manifest = _object(value, "manifest")
    if type(manifest.get("schema_version")) is not int or manifest["schema_version"] != 1:
        raise SpecError("unsupported manifest schema_version")
    _identifier(manifest.get("id"), "model.id")
    fixture = manifest.get("fixture_only")
    if not isinstance(fixture, bool):
        raise SpecError("fixture_only must be boolean")
    qualification = manifest.get("qualification")
    allowed_qualifications = ("fixture_only",) if fixture else ("candidate", "qualified")
    if qualification not in allowed_qualifications:
        raise SpecError("qualification does not match the fixture flag")
    if production and fixture:
        raise SpecError("synthetic manifests cannot be installed")
    if not isinstance(manifest.get("license_id"), str) or not manifest["license_id"].strip():
        raise SpecError("license metadata required")
    revision = manifest.get("revision")
    if not isinstance(revision, str) or not _REVISION.fullmatch(revision):
        raise SpecError("immutable 40-hex revision required")
    artifact = _object(manifest.get("artifact"), "artifact")
    filename = artifact.get("filename")
    if not isinstance(filename, str) or not _MODEL_FILE.fullmatch(filename):
        raise SpecError("artifact must be a plain GGUF filename")
    digest = artifact.get("sha256")
    if not isinstance(digest, str) or not _HASH.fullmatch(digest):
        raise SpecError("artifact sha256 required")
    _integer(artifact.get("size_bytes"), "artifact.size_bytes", 1)
    if production and qualification != "qualified":
        raise SpecError("production admission requires task qualification")
    # This is metadata validation only: it does not fetch bytes, authenticate a
    # publisher, confirm a license, or reproduce qualification evidence.


def residency_peaks(value: Any) -> tuple[int, ...]:
    """Validate illustrative residency waves and return their estimated MiB.

    The available budget has already excluded unrelated host/VM commitments.
    All remaining app, worker, safety, resident-model, and context allocations
    are explicitly counted here. These inputs are hypothetical fixture data.
    """
    plan = _object(value, "residency plan")
    if type(plan.get("schema_version")) is not int or plan["schema_version"] != 1:
        raise SpecError("unsupported residency schema_version")
    if plan.get("source_kind") != "hypothetical_fixture":
        raise SpecError("residency examples must be labeled hypothetical_fixture")
    budget = _integer(plan.get("available_budget_mib"), "available_budget_mib", 1)
    overhead = sum(
        _integer(plan.get(key), key)
        for key in ("application_mib", "worker_mib", "reserve_mib")
    )
    models = _object(plan.get("models"), "models")
    agents = _object(plan.get("agents"), "agents")
    if not models or not agents:
        raise SpecError("models and agents must be nonempty")
    for model_id, raw in models.items():
        _identifier(model_id, "model id")
        model = _object(raw, "model")
        _integer(model.get("fixed_mib"), "model.fixed_mib", 1)
    for agent_id, raw in agents.items():
        _identifier(agent_id, "agent id")
        agent = _object(raw, "agent")
        if not isinstance(agent.get("model"), str) or agent["model"] not in models:
            raise SpecError("agent refers to an unknown model")
        _integer(agent.get("context_mib"), "agent.context_mib")
    waves = _list(plan.get("waves"), "waves")
    if not waves:
        raise SpecError("at least one residency wave is required")
    peaks: list[int] = []
    for raw in waves:
        wave = _object(raw, "wave")
        resident = _list(wave.get("resident_models"), "resident_models")
        active = _list(wave.get("active_agents"), "active_agents")
        if any(not isinstance(x, str) or x not in models for x in resident):
            raise SpecError("unknown resident model")
        if any(not isinstance(x, str) or x not in agents for x in active):
            raise SpecError("unknown active agent")
        if len(set(resident)) != len(resident) or len(set(active)) != len(active):
            raise SpecError("duplicate residency allocation")
        if any(agents[x]["model"] not in resident for x in active):
            raise SpecError("active agent model is not resident")
        peak = overhead + sum(models[x]["fixed_mib"] for x in resident)
        peak += sum(agents[x]["context_mib"] for x in active)
        peak += _integer(wave.get("transition_extra_mib", 0), "transition_extra_mib")
        peak += _integer(wave.get("retained_context_mib", 0), "retained_context_mib")
        if peak > budget:
            raise SpecError(f"residency needs {peak} MiB but budget is {budget} MiB")
        peaks.append(peak)
    return tuple(peaks)


def sum_amounts(values: Any, *, scale: int = 2) -> str:
    """Exact single-currency fixture calculation; no rounding or float input."""
    scale = _integer(scale, "scale")
    if scale > 6:
        raise SpecError("scale exceeds reference contract")
    values = _list(values, "amounts")
    if len(values) > 100000:
        raise SpecError("too many reference amounts")
    total = 0
    factor = 10**scale
    for value in values:
        if not isinstance(value, str) or len(value) > 64 or not _AMOUNT.fullmatch(value):
            raise SpecError("amount must be a canonical decimal string")
        negative = value.startswith("-")
        unsigned = value[1:] if negative else value
        whole, _separator, fraction = unsigned.partition(".")
        if len(fraction) > scale:
            raise SpecError("fraction requires explicit rounding policy")
        units = int(whole) * factor + int(fraction.ljust(scale, "0") or "0")
        if negative:
            units = -units
        if not _INT64_MIN <= units <= _INT64_MAX:
            raise SpecError("input exceeds signed 64-bit minor units")
        total += units
    if not _INT64_MIN <= total <= _INT64_MAX:
        raise SpecError("total exceeds signed 64-bit minor units")
    sign = "-" if total < 0 else ""
    absolute = abs(total)
    if scale == 0:
        return f"{sign}{absolute}"
    return f"{sign}{absolute // factor}.{absolute % factor:0{scale}d}"


_MAIL_TRANSITIONS = {
    ("DRAFT", "authorize"): "APPROVED",
    ("DRAFT", "cancel"): "CANCELLED",
    ("APPROVED", "start_submission"): "SENDING",
    ("APPROVED", "cancel"): "CANCELLED",
    ("SENDING", "server_accepts"): "ACCEPTED",
    ("SENDING", "proven_pre_submission_failure"): "APPROVED",
    ("SENDING", "definitive_rejection"): "FAILED",
    ("SENDING", "outcome_uncertain"): "UNKNOWN",
    ("UNKNOWN", "operator_confirms_accepted"): "ACCEPTED",
    ("UNKNOWN", "operator_requests_new_draft"): "DRAFT",
}


def mail_transition(state: str, event: str) -> str:
    """Reference transitions only; caller authentication is not implemented."""
    try:
        return _MAIL_TRANSITIONS[(state, event)]
    except (KeyError, TypeError) as exc:
        raise SpecError("invalid or unauthorized-by-state mail transition") from exc
