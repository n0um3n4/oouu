export const statusLabels = {
  queued: "Queued",
  running: "Running",
  cancelling: "Stopping",
  cancelled: "Cancelled",
  failed: "Failed",
  interrupted: "Interrupted",
  demo_revision_changed: "Template updated",
  succeeded: "Completed",
} as const;

export type RunStatus = keyof typeof statusLabels;

export interface Run {
  readonly id: string;
  readonly workflowId: string;
  readonly status: RunStatus;
  readonly report: "demo" | "sales";
  readonly retryable: boolean;
  readonly retryOf: string | null;
}

export interface DemoTemplate {
  readonly id: string;
  readonly title: string;
}

export interface DemoReport {
  readonly title: string;
  readonly sources: readonly { name: string; digest: string }[];
  readonly result: Readonly<Record<string, unknown>>;
}

export interface Preview {
  readonly currency: string;
  readonly total: string;
  readonly rows: number;
  readonly source: string;
  readonly sourceDigest: string;
  readonly recipient: string;
  readonly subject: string;
  readonly body: string;
}

type SetupCheck<T> =
  | { readonly status: "passed"; readonly details: T }
  | { readonly status: "blocked"; readonly action: string };

type VisibleCgroup =
  | { readonly status: "unknown" | "no_visible_limit" }
  | { readonly status: "limited"; readonly headroomBytes: number };

interface SetupHardware {
  readonly os: string;
  readonly architecture: string;
  readonly availableBytes: number | null;
  readonly visibleCgroup: VisibleCgroup;
}

export interface EvaluationCandidate {
  readonly id: string;
  readonly licenseId: string;
  readonly sizeBytes: number;
}

const evaluationIssues = {
  unsupported_platform: "Local CPU evaluation uses Linux x86-64.",
  unknown_memory: "oouu could not determine how much memory is available for evaluation.",
  insufficient_memory: "Free memory to evaluate one of the pinned models.",
  insufficient_storage: "Free space in the model folder for a candidate that fits your available memory.",
} as const;

export type EvaluationRecommendation =
  | { readonly status: "recommended"; readonly candidateId: string; readonly estimatedMemoryBytes: number }
  | { readonly status: "unavailable"; readonly explanation: string };

interface EvaluationSetup {
  readonly hardware?: SetupHardware;
  readonly evaluationCandidates?: readonly EvaluationCandidate[];
  readonly evaluationRecommendation?: EvaluationRecommendation;
  readonly modelStorage?: SetupCheck<{ readonly directory: string; readonly availableBytes: number }>;
}

export type SetupReport = EvaluationSetup & ({
  readonly mode?: undefined;
  readonly storage: SetupCheck<{ readonly availableBytes: number }>;
  readonly docker: SetupCheck<{
    readonly engineVersion: string;
    readonly engineMemoryBytes: number;
    readonly workerMemoryBytes: number;
  }>;
} | { readonly mode: "packaged" });

const downloadStates = [
  "ready", "saved", "downloading", "pausing", "paused", "verified", "transfer_failed",
  "integrity_failed", "storage_full", "busy", "unavailable",
] as const;

export interface ModelDownload {
  readonly status: typeof downloadStates[number];
  readonly receivedBytes: number;
}

interface SalesSourceColumns {
  readonly orderId: string;
  readonly currency: string;
  readonly amount: string;
}

export interface ImportEmailDraft {
  readonly subject: string;
  readonly body: string;
}

export type ImportReceipt =
  | { readonly status: "running"; readonly storageExhausted: boolean }
  | { readonly status: "rejected" | "interrupted" | "low_memory" }
  | { readonly status: "unavailable"; readonly retryAllowed: boolean }
  | {
    readonly status: "complete";
    readonly total: string;
    readonly rows: number;
    readonly digest: string;
    readonly report: string;
    readonly draft?: ImportEmailDraft;
    readonly sourceColumns?: SalesSourceColumns;
  };

class InvalidReply extends Error {
  constructor() {
    super("OOUU returned an invalid response.");
  }
}

function object(value: unknown): Record<string, unknown> {
  if (typeof value !== "object" || value === null || Array.isArray(value)) {
    throw new InvalidReply();
  }
  return value as Record<string, unknown>;
}

function text(value: unknown): string {
  if (typeof value !== "string" || value.length > 65_536) {
    throw new InvalidReply();
  }
  return value;
}

function isRunStatus(status: unknown): status is RunStatus {
  return typeof status === "string" && Object.hasOwn(statusLabels, status);
}

export function parseSession(value: unknown): string {
  const token = text(object(value).token);
  if (!/^[A-Za-z0-9_-]{43}$/.test(token)) {
    throw new InvalidReply();
  }
  return token;
}

export function parseRunHistory(value: unknown): { runs: Run[]; storageExhausted: boolean } {
  const { runs, storage_exhausted: storageExhausted = false } = object(value);
  if (!Array.isArray(runs) || runs.length > 50 || typeof storageExhausted !== "boolean") {
    throw new InvalidReply();
  }
  const rows = runs.map((item: unknown): Run => {
    const { id, status, workflow_id, report = "sales", retryable = false, retry_of = null } = object(item);
    if (!isRunStatus(status) || (report !== "demo" && report !== "sales") || typeof retryable !== "boolean") {
      throw new InvalidReply();
    }
    if (retryable && (status !== "interrupted" || report !== "demo")) {
      throw new InvalidReply();
    }
    const run = runId(id);
    const retryOf = retry_of === null ? null : runId(retry_of);
    if (retryOf !== null && BigInt(retryOf) >= BigInt(run)) {
      throw new InvalidReply();
    }
    return { id: run, workflowId: text(workflow_id), status, report, retryable, retryOf };
  });
  return { runs: rows, storageExhausted };
}

function runId(value: unknown): string {
  if (typeof value !== "string" || !/^[1-9][0-9]{0,18}$/.test(value)
      || BigInt(value) > 9_223_372_036_854_775_807n) {
    throw new InvalidReply();
  }
  return value;
}

export function parseStart(value: unknown): string {
  return runId(object(value).id);
}

function byteCount(value: unknown): number {
  if (typeof value !== "number" || !Number.isSafeInteger(value) || value < 0) {
    throw new InvalidReply();
  }
  return value;
}

function setupCheck<T>(value: unknown, readDetails: (value: unknown) => T): SetupCheck<T> {
  const { status, details, action } = object(value);
  if (status === "passed") {
    return { status, details: readDetails(details) };
  }
  if (status === "blocked" && typeof action === "string" && action.trim().length > 0) {
    return { status, action };
  }
  throw new InvalidReply();
}

function readVisibleCgroup(value: unknown): VisibleCgroup {
  const { status, headroom_bytes: headroom } = object(value);
  if (status === "limited") {
    return { status, headroomBytes: byteCount(headroom) };
  }
  if (status === "unknown" || status === "no_visible_limit") {
    return { status };
  }
  throw new InvalidReply();
}

function readSetupHardware(value: unknown): SetupHardware {
  const { os, architecture, memory } = object(value);
  const { proc_available_bytes: available, visible_cgroup: cgroup } = object(memory);
  return {
    os: text(os),
    architecture: text(architecture),
    availableBytes: available === null ? null : byteCount(available),
    visibleCgroup: readVisibleCgroup(cgroup),
  };
}

function readEvaluationCandidates(value: unknown): EvaluationCandidate[] {
  if (!Array.isArray(value)) {
    throw new InvalidReply();
  }
  return value.map((entry: unknown) => {
    const { id, license_id: license, qualification, size_bytes: size } = object(entry);
    const sizeBytes = byteCount(size);
    if (qualification !== "candidate" || sizeBytes === 0) {
      throw new InvalidReply();
    }
    return { id: text(id), licenseId: text(license), sizeBytes };
  });
}

function readEvaluationRecommendation(
  value: unknown, candidates: readonly EvaluationCandidate[],
): EvaluationRecommendation {
  const advice = object(value);
  if (advice.status === "recommended") {
    const candidateId = text(advice.candidate_id);
    const estimatedMemoryBytes = byteCount(advice.estimated_memory_bytes);
    if (!candidates.some((candidate) => candidate.id === candidateId) || estimatedMemoryBytes === 0) {
      throw new InvalidReply();
    }
    return { status: advice.status, candidateId, estimatedMemoryBytes };
  }
  if (advice.status === "unavailable" && typeof advice.reason === "string"
      && Object.hasOwn(evaluationIssues, advice.reason)) {
    return { status: advice.status, explanation: evaluationIssues[advice.reason as keyof typeof evaluationIssues] };
  }
  throw new InvalidReply();
}

function readModelStorage(value: unknown) {
  return setupCheck(value, (details) => {
    const storage = object(details);
    const directory = text(storage.directory);
    if (!directory.startsWith("/")) {
      throw new InvalidReply();
    }
    return { directory, availableBytes: byteCount(storage.available_bytes) };
  });
}

export function parseModelDownload(value: unknown, expectedSize: number): ModelDownload {
  const { status, received_bytes: received, size_bytes: size } = object(value);
  const state = downloadStates.find((allowed) => allowed === status);
  const receivedBytes = byteCount(received);
  if (state === undefined || size !== expectedSize || receivedBytes > expectedSize
      || ((state === "saved" || state === "verified") && receivedBytes !== expectedSize)) {
    throw new InvalidReply();
  }
  return { status: state, receivedBytes };
}

export function parseSetupReport(value: unknown): SetupReport | undefined {
  const { report, hardware, evaluation_candidates: candidates, evaluation_recommendation: advice } = object(value);
  if (report === null) {
    return undefined;
  }
  const { schema_version: version, storage, docker, model_storage: modelStorage, mode } = object(report);
  if (version !== 1 || (mode !== undefined && mode !== "packaged")) {
    throw new InvalidReply();
  }
  const evaluationCandidates = candidates === undefined ? undefined : readEvaluationCandidates(candidates);
  const evaluation: EvaluationSetup = {
    ...(hardware === undefined ? {} : { hardware: readSetupHardware(hardware) }),
    ...(evaluationCandidates === undefined ? {} : { evaluationCandidates }),
    ...(advice === undefined ? {} : { evaluationRecommendation: readEvaluationRecommendation(advice, evaluationCandidates ?? []) }),
  };
  if (mode === "packaged") {
    return { mode, ...evaluation, modelStorage: readModelStorage(modelStorage) };
  }
  return {
    storage: setupCheck(storage, (details) => ({ availableBytes: byteCount(object(details).available_bytes) })),
    docker: setupCheck(docker, (details) => {
      const engine = object(details);
      const engineVersion = text(engine.engine_version);
      const engineMemoryBytes = byteCount(engine.engine_memory_bytes);
      const workerMemoryBytes = byteCount(engine.required_container_memory_bytes);
      if (engineVersion.trim().length === 0 || workerMemoryBytes === 0 || engineMemoryBytes < workerMemoryBytes) {
        throw new InvalidReply();
      }
      return { engineVersion, engineMemoryBytes, workerMemoryBytes };
    }),
    ...evaluation,
    ...(modelStorage === undefined ? {} : { modelStorage: readModelStorage(modelStorage) }),
  };
}

export function parseImportAvailability(value: unknown): { readonly enabled: boolean; readonly latest?: string } {
  const { enabled, latest } = object(value);
  if (typeof enabled !== "boolean") {
    throw new InvalidReply();
  }
  if (latest === undefined) {
    return { enabled };
  }
  if (!enabled || typeof latest !== "string" || !/^[a-f0-9]{32}$/.test(latest)) {
    throw new InvalidReply();
  }
  return { enabled, latest };
}

export function checkImportId(value: unknown, expected: string): void {
  if (object(value).id !== expected) {
    throw new InvalidReply();
  }
}

function columnName(value: unknown): string {
  if (typeof value !== "string" || !/^[a-z][a-z0-9_]{0,63}$/.test(value)) {
    throw new InvalidReply();
  }
  return value;
}

function parseSourceColumns(value: unknown): SalesSourceColumns {
  const columns = object(value);
  if (Object.keys(columns).length !== 3) {
    throw new InvalidReply();
  }
  const orderId = columnName(columns.order_id);
  const currency = columnName(columns.currency);
  const amount = columnName(columns.amount);
  if (new Set([orderId, currency, amount]).size !== 3) {
    throw new InvalidReply();
  }
  return { orderId, currency, amount };
}

function parseImportEmailDraft(value: unknown, report: string): ImportEmailDraft {
  const draft = object(value);
  if (Object.keys(draft).length !== 3 || draft.state !== "DRAFT"
      || draft.subject !== "Sales summary" || draft.body !== report) {
    throw new InvalidReply();
  }
  return { subject: draft.subject, body: report };
}

export function parseImportReceipt(value: unknown): ImportReceipt {
  const {
    status, summary, report, draft, retry_allowed: retryAllowed, storage_exhausted: storageExhausted = false,
  } = object(value);
  if (status === "running") {
    if (typeof storageExhausted !== "boolean") {
      throw new InvalidReply();
    }
    return { status, storageExhausted };
  }
  if (status === "rejected" || status === "interrupted" || status === "low_memory") {
    return { status };
  }
  if (status === "unavailable") {
    if (retryAllowed !== undefined && typeof retryAllowed !== "boolean") {
      throw new InvalidReply();
    }
    return { status, retryAllowed: retryAllowed ?? false };
  }
  if (status !== "complete") {
    throw new InvalidReply();
  }
  const { currency, rows, total, source_sha256: digest, csv_contract: csvContract, source_columns: columns } =
    object(summary);
  if (currency !== "MXN" || typeof rows !== "number" || !Number.isInteger(rows) || rows < 1 || rows > 1000
      || typeof total !== "string" || !/^-?(0|[1-9][0-9]{0,16})\.[0-9]{2}$/.test(total) || total === "-0.00"
      || typeof digest !== "string" || !/^[a-f0-9]{64}$/.test(digest)
      || typeof report !== "string" || report.length > 1024 || report.trim().length === 0) {
    throw new InvalidReply();
  }
  const completed: ImportReceipt = {
    status, total, rows, digest, report,
    ...(draft === undefined ? {} : { draft: parseImportEmailDraft(draft, report) }),
  };
  if (csvContract === "synthetic-sales-csv-v2") {
    return { ...completed, sourceColumns: parseSourceColumns(columns) };
  }
  if (columns !== undefined) {
    throw new InvalidReply();
  }
  return completed;
}

export function parseDemoCatalogue(value: unknown): DemoTemplate[] {
  const { demos } = object(value);
  if (!Array.isArray(demos)) {
    throw new InvalidReply();
  }
  return demos.map((item: unknown) => {
    const { id, title } = object(item);
    if (typeof id !== "string" || !/^[a-z][a-z0-9-]{0,63}$/.test(id)) {
      throw new InvalidReply();
    }
    return { id, title: text(title) };
  });
}

export function parseDemoReport(value: unknown, template: string): DemoReport {
  const report = object(value);
  if (report.schema_version !== 1 || report.template !== template || !Array.isArray(report.sources)) {
    throw new InvalidReply();
  }
  const sources = report.sources.map((item: unknown) => {
    const { name, sha256 } = object(item);
    const digest = text(sha256);
    if (!/^[a-f0-9]{64}$/.test(digest)) {
      throw new InvalidReply();
    }
    return { name: text(name), digest };
  });
  return { title: text(report.title), sources, result: object(report.result) };
}

export function parsePreview(value: unknown): Preview {
  const preview = object(value);
  const draft = object(preview.draft);
  const currency = text(preview.currency);
  const total = text(preview.total);
  const sourceDigest = text(preview.source_sha256);
  const rows = preview.rows;
  if (draft.state !== "DRAFT" || preview.email !== "not_sent"
      || !/^[A-Z]{3}$/.test(currency) || !/^-?(0|[1-9][0-9]*)\.[0-9]{2}$/.test(total)
      || !/^[a-f0-9]{64}$/.test(sourceDigest)
      || typeof rows !== "number" || !Number.isSafeInteger(rows) || rows < 0) {
    throw new InvalidReply();
  }
  return {
    currency,
    total,
    rows,
    source: text(preview.source),
    sourceDigest,
    recipient: text(draft.recipient),
    subject: text(draft.subject),
    body: text(draft.body),
  };
}
