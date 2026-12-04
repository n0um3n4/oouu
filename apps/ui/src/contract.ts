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

export function parseRuns(value: unknown): Run[] {
  const { runs } = object(value);
  if (!Array.isArray(runs) || runs.length > 50) {
    throw new InvalidReply();
  }
  return runs.map((item: unknown): Run => {
    const { id, status, workflow_id } = object(item);
    if (typeof id !== "string" || !/^[1-9][0-9]{0,18}$/.test(id)
        || BigInt(id) > 9_223_372_036_854_775_807n || !isRunStatus(status)) {
      throw new InvalidReply();
    }
    return { id, workflowId: text(workflow_id), status };
  });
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
