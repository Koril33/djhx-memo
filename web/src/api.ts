import { imageDimensions } from "./browser-images";

export interface Session {
  user_id: string;
  username: string;
  device_id: string;
  expires_at: string;
  epoch: string;
  protocol_version: number;
  session_tag: string;
}

export interface Credentials {
  username: string;
  password: string;
  device_id: string;
  device_name: string;
}

export interface Conflict {
  source_note_id: string;
  source_device_id: string;
  source_device_name: string;
  source_op_id: string;
  reason: string;
  detected_at: string;
}

interface NoteMetadata {
  id: string;
  rev: string;
  seq: string;
  deleted: boolean;
  created_at: string;
  updated_at: string;
  conflict: Conflict | null;
}

export interface Note extends NoteMetadata {
  content: string;
  purged: boolean;
}

export interface NoteSummary extends NoteMetadata {
  title: string;
  title_segments: { text: string; hit: boolean }[];
  hit_count: number;
  snippet: string;
  segments: { text: string; hit: boolean }[];
}

export interface NotePage {
  notes: NoteSummary[];
  next_cursor: string | null;
}

export interface SyncStatus {
  epoch: string;
  head_seq: string;
  protocol_version: number;
  capabilities?: string[];
}

export interface Device {
  id: string;
  name: string;
  created_at: string;
  last_seen_at: string | null;
  expires_at: string;
  revoked_at: string | null;
  can_remove?: boolean;
}

export interface AttachmentLimits {
  uploads_enabled: boolean;
  quota_bytes: number;
  stored_bytes: number;
  max_file_bytes: number;
  max_long_edge: number;
  max_pixels: number;
  allowed_mime: string[];
}

export interface Attachment {
  digest: string;
  mime: string;
  size: number;
  width: number;
  height: number;
}

export interface ShareState {
  note_id: string;
  note_rev: string;
  version: string;
  share: { url: string; created_at: string; expires_at: string } | null;
}

export interface ShareOperation {
  action: "create" | "rotate" | "revoke";
  expected_version: string;
  expected_note_rev?: string;
  expires_in?: number;
  request_id?: string;
}

interface ErrorBody {
  code: string;
  message: string;
  retryable: boolean;
}

export interface WriteResult {
  op_id: string | null;
  status: "accepted" | "conflict" | "already_deleted" | "error";
  note_id?: string;
  rev?: string;
  seq?: string;
  conflict_note_id?: string;
  conflict_rev?: string;
  conflict_seq?: string;
  error?: ErrorBody;
}

interface RevisionAnchor {
  id: string;
  baseRev: string;
  epoch: string;
  opId?: string;
}

interface NoteWrite extends RevisionAnchor {
  content: string;
  deleted?: boolean;
}

export class ApiError extends Error {
  constructor(
    public readonly code: string,
    public readonly status: number,
    public readonly retryable = false,
  ) {
    super(code);
    this.name = "ApiError";
  }
}

const prefix = "/web-api";
const maxImageBytes = 3 * 1024 * 1024;
let tag: string | undefined;
let authAttempt = 0;

export function boundSessionTag() {
  return tag;
}

export function forgetSession() {
  authAttempt++;
  tag = undefined;
}

async function request(
  path: string,
  init: RequestInit = {},
  binding = tag,
  requiresSession = true,
) {
  if (requiresSession && !binding) throw new ApiError("AUTH_REQUIRED", 401);
  const headers = new Headers(init.headers);
  if (requiresSession && binding) headers.set("X-Memo-Web-Session", binding);
  const pathname = path.split("?", 1)[0];
  if (
    pathname.startsWith("/v1/") ||
    pathname === "/export" ||
    pathname === "/notes/set-deleted"
  ) {
    headers.set("X-Memo-Protocol", "2");
  }
  let response: Response;
  try {
    response = await fetch(prefix + path, {
      ...init,
      headers,
      credentials: "same-origin",
      cache: "no-store",
      redirect: "error",
    });
  } catch (error) {
    if (init.signal?.aborted) throw error;
    throw new ApiError("NETWORK_ERROR", 0, true);
  }
  if (requiresSession && binding !== tag)
    throw new ApiError("WEB_SESSION_CHANGED", 401);
  if (!response.ok) {
    const data = (await response.json().catch(() => null)) as {
      error?: ErrorBody;
    } | null;
    // Strict deletion only returns per-operation conflicts, bound to op_id.
    // A top-level conflict cannot prove which deletion was rejected.
    if (response.status === 409 && (
      (path === "/notes/set-deleted" &&
        (data?.error?.code === "WEB_NOTE_CHANGED" || data?.error?.code === "NOTE_PURGED")) ||
      (path === "/v1/notes/purge" && typeof data?.error?.retryable !== "boolean")
    )) {
      throw new ApiError("INVALID_WRITE_RESPONSE", 502, true);
    }
    throw new ApiError(
      data?.error?.code ?? `HTTP_${response.status}`,
      response.status,
      data?.error?.retryable ?? response.status >= 500,
    );
  }
  return response;
}

function withJson(body: unknown): RequestInit {
  return {
    method: "POST",
    body: JSON.stringify(body),
    headers: { "Content-Type": "application/json" },
  };
}

async function json<T>(path: string, init?: RequestInit): Promise<T> {
  const binding = tag;
  const response = await request(path, init, binding);
  const data = (await response.json()) as T;
  if (binding !== tag) throw new ApiError("WEB_SESSION_CHANGED", 401);
  return data;
}

function epochHeaders(epoch: string): Record<string, string> {
  return { "X-Memo-Epoch": epoch };
}

async function authenticate(
  path: string,
  init?: RequestInit,
): Promise<Session> {
  const attempt = ++authAttempt;
  const response = await request(path, init, undefined, false);
  const data = (await response.json()) as Session;
  if (attempt !== authAttempt) throw new ApiError("WEB_SESSION_CHANGED", 401);
  if (data.protocol_version !== 2 || !data.session_tag)
    throw new ApiError("PROTOCOL_UNSUPPORTED", 426);
  tag = data.session_tag;
  return data;
}

export function session(): Promise<Session> {
  return authenticate("/session");
}

export async function inspectSession(): Promise<Session> {
  const response = await request("/session", {}, undefined, false);
  return response.json() as Promise<Session>;
}

export function login(credentials: Credentials): Promise<Session> {
  return authenticate("/login", withJson(credentials));
}

export function register(
  credentials: Credentials & { invite_code: string },
): Promise<Session> {
  return authenticate("/register", withJson(credentials));
}

export async function logout(): Promise<void> {
  const current = tag;
  await request("/logout", { method: "POST" }, current);
  if (tag === current) forgetSession();
}

export function listNotes(
  filters: {
    deleted?: boolean | "all";
    query?: string;
    limit?: number;
    cursor?: string;
  } = {},
  signal?: AbortSignal,
) {
  const query = new URLSearchParams();
  if (filters.deleted !== undefined)
    query.set("deleted", String(filters.deleted));
  if (filters.query) query.set("query", filters.query);
  if (filters.limit !== undefined) query.set("limit", String(filters.limit));
  if (filters.cursor) query.set("cursor", filters.cursor);
  return json<NotePage>(query.size ? `/notes?${query}` : "/notes", { signal });
}

export function getNote(id: string, signal?: AbortSignal) {
  return json<Note>(`/notes/${encodeURIComponent(id)}`, { signal });
}

export function status(signal?: AbortSignal) {
  return json<SyncStatus>("/v1/sync/status", { signal });
}

const maxCounter = 9223372036854775807n;
const uuidV4 =
  /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/;

function decimal(value: unknown): value is string {
  // Committed revisions, sequences and share write versions are positive int64s.
  return (
    typeof value === "string" &&
    /^[1-9][0-9]{0,18}$/.test(value) &&
    BigInt(value) <= maxCounter
  );
}

/** Compare protocol counters exactly, allowing a new note's zero base. */
export function newerRevision(candidate: unknown, base: string): boolean {
  return (
    decimal(candidate) &&
    (base === "0" || decimal(base)) &&
    BigInt(candidate) > BigInt(base)
  );
}

function validWriteResult(input: NoteWrite, first: WriteResult): boolean {
  switch (first?.status) {
    case "accepted":
      return (
        first.note_id === input.id &&
        decimal(first.rev) &&
        (input.baseRev === "0" || decimal(input.baseRev)) &&
        BigInt(first.rev) === BigInt(input.baseRev) + 1n &&
        decimal(first.seq)
      );
    case "already_deleted":
      return (
        input.deleted === true &&
        first.note_id === input.id &&
        newerRevision(first.rev, input.baseRev) &&
        decimal(first.seq)
      );
    case "conflict":
      // Only the copy advances the account sequence. The unchanged original
      // carries its current revision but no seq in the server response.
      return (
        first.note_id === input.id &&
        newerRevision(first.rev, input.baseRev) &&
        typeof first.conflict_note_id === "string" &&
        uuidV4.test(first.conflict_note_id) &&
        first.conflict_note_id !== input.id &&
        first.conflict_rev === "1" &&
        decimal(first.conflict_seq)
      );
    case "error":
      return !!first.error?.code;
    default:
      return false;
  }
}

async function writeNote(path: string, input: NoteWrite): Promise<WriteResult> {
  const op_id = input.opId ?? crypto.randomUUID();
  const result = await json<{ epoch: string; results: WriteResult[] }>(
    path,
    withJson({
      epoch: input.epoch,
      ops: [
        {
          op_id,
          note_id: input.id,
          base_rev: input.baseRev,
          content: input.content,
          deleted: input.deleted ?? false,
        },
      ],
    }),
  );
  const first = result.results[0];
  if (
    result.epoch !== input.epoch ||
    result.results.length !== 1 ||
    first?.op_id !== op_id
  ) {
    throw new ApiError("INVALID_WRITE_RESPONSE", 502, true);
  }
  if (first.error) {
    if (
      first.status !== "error" ||
      typeof first.error.code !== "string" ||
      !first.error.code ||
      typeof first.error.retryable !== "boolean"
    ) {
      throw new ApiError("INVALID_WRITE_RESPONSE", 502, true);
    }
    throw new ApiError(first.error.code, 409, first.error.retryable);
  }
  if (
    !validWriteResult(input, first) ||
    (path === "/notes/set-deleted" && first.status !== "accepted")
  )
    throw new ApiError("INVALID_WRITE_RESPONSE", 502, true);
  return first;
}

export function saveNote(input: NoteWrite) {
  return writeNote("/v1/sync/push", input);
}

export function setDeleted(input: NoteWrite & { deleted: boolean }) {
  return writeNote("/notes/set-deleted", input);
}

export async function purgeNote(input: RevisionAnchor) {
  const response = await json<{ epoch: string; note: Note }>(
    "/v1/notes/purge",
    withJson({
      epoch: input.epoch,
      op_id: input.opId ?? crypto.randomUUID(),
      note_id: input.id,
      base_rev: input.baseRev,
    }),
  );
  if (
    response.epoch !== input.epoch ||
    response.note?.id !== input.id ||
    response.note.purged !== true ||
    response.note.deleted !== true ||
    response.note.content !== "" ||
    response.note.conflict !== null ||
    !decimal(response.note.rev) ||
    !decimal(response.note.seq)
  ) {
    throw new ApiError("INVALID_WRITE_RESPONSE", 502, true);
  }
  return response.note;
}

export async function listDevices(signal?: AbortSignal) {
  return (await json<{ devices: Device[] }>("/v1/devices", { signal })).devices;
}

export async function forgetDevice(id: string) {
  await request(`/v1/devices/${encodeURIComponent(id)}/record`, {
    method: "DELETE",
  });
}

export async function revokeDevice(id: string) {
  await request(`/v1/devices/${encodeURIComponent(id)}`, { method: "DELETE" });
}

export function attachmentLimits(epoch: string, signal?: AbortSignal) {
  return json<AttachmentLimits>("/v1/attachments/limits", {
    headers: epochHeaders(epoch),
    signal,
  });
}

async function digestOf(bytes: ArrayBuffer): Promise<string> {
  const hash = new Uint8Array(await crypto.subtle.digest("SHA-256", bytes));
  return Array.from(hash, (byte) => byte.toString(16).padStart(2, "0")).join(
    "",
  );
}

function shaPath(digest: string): string {
  if (!/^[a-f0-9]{64}$/.test(digest))
    throw new ApiError("ATTACHMENT_INVALID_DIGEST", 400);
  return `/v1/attachments/sha256/${digest}`;
}

export async function putImage(
  file: Blob,
  epoch: string,
  signal?: AbortSignal,
): Promise<Attachment> {
  const binding = tag;
  if (
    !file.size ||
    file.size > maxImageBytes ||
    !["image/png", "image/jpeg"].includes(file.type)
  ) {
    throw new ApiError("ATTACHMENT_INVALID_IMAGE", 400);
  }
  const digest = await digestOf(await file.arrayBuffer());
  if (tag !== binding) throw new ApiError("WEB_SESSION_CHANGED", 401);
  const response = await request(
    shaPath(digest),
    {
      method: "PUT",
      body: file,
      headers: { ...epochHeaders(epoch), "Content-Type": file.type },
      signal,
    },
    binding,
  );
  const result = (await response.json()) as Attachment;
  if (tag !== binding) throw new ApiError("WEB_SESSION_CHANGED", 401);
  if (
    response.headers.get("X-Memo-Epoch") !== epoch ||
    result.digest !== digest ||
    result.mime !== file.type ||
    result.size !== file.size ||
    !validDimension(result.width) ||
    !validDimension(result.height)
  ) {
    throw new ApiError("ATTACHMENT_INVALID_RESPONSE", 502, true);
  }
  return result;
}

function validDimension(value: number) {
  return Number.isInteger(value) && value > 0 && value <= 2048;
}

export async function getImage(
  digest: string,
  epoch: string,
  signal?: AbortSignal,
): Promise<Blob> {
  const binding = tag;
  const response = await request(
    shaPath(digest),
    { headers: epochHeaders(epoch), signal },
    binding,
  );
  const mime = response.headers.get("Content-Type");
  const length = Number(response.headers.get("Content-Length"));
  const width = Number(response.headers.get("X-Attachment-Width"));
  const height = Number(response.headers.get("X-Attachment-Height"));
  const reader = response.body?.getReader();
  if (
    response.headers.get("X-Memo-Epoch") !== epoch ||
    !reader ||
    (mime !== "image/png" && mime !== "image/jpeg") ||
    !Number.isInteger(length) ||
    length <= 0 ||
    length > maxImageBytes ||
    !validDimension(width) ||
    !validDimension(height)
  ) {
    await reader?.cancel();
    throw new ApiError("ATTACHMENT_INVALID_RESPONSE", 502, true);
  }
  const bytes = new Uint8Array(length);
  let offset = 0;
  try {
    for (;;) {
      const { done, value } = await reader.read();
      if (done) break;
      if (offset + value.length > length) {
        await reader.cancel();
        throw new ApiError("ATTACHMENT_INVALID_RESPONSE", 502, true);
      }
      bytes.set(value, offset);
      offset += value.length;
    }
  } finally {
    reader.releaseLock();
  }
  if (offset !== length || (await digestOf(bytes.buffer)) !== digest) {
    throw new ApiError("ATTACHMENT_DIGEST_MISMATCH", 502, true);
  }
  try {
    const [actualWidth, actualHeight] = imageDimensions(bytes.buffer, mime);
    if (actualWidth !== width || actualHeight !== height)
      throw new Error("Mismatched dimensions");
  } catch {
    throw new ApiError("ATTACHMENT_INVALID_RESPONSE", 502, true);
  }
  if (tag !== binding) throw new ApiError("WEB_SESSION_CHANGED", 401);
  return new Blob([bytes], { type: mime });
}

export async function downloadExport(
  options: {
    epoch: string;
    noteIds?: string[];
    deleted?: boolean | "all";
    attachments?: "complete" | "text";
  },
  signal?: AbortSignal,
): Promise<Blob> {
  const params = new URLSearchParams();
  for (const id of options.noteIds ?? []) params.append("note_id", id);
  if (options.deleted !== undefined)
    params.set("deleted", String(options.deleted));
  if (options.attachments) params.set("attachments", options.attachments);
  const binding = tag;
  const response = await request(
    params.size ? `/export?${params}` : "/export",
    { headers: epochHeaders(options.epoch), signal },
    binding,
  );
  if (response.headers.get("Content-Type") !== "application/zip")
    throw new ApiError("INVALID_EXPORT_RESPONSE", 502);
  const archive = await response.blob();
  if (tag !== binding) throw new ApiError("WEB_SESSION_CHANGED", 401);
  return archive;
}

function sharePath(id: string) {
  return `/v1/notes/${encodeURIComponent(id)}/share`;
}

export function getShare(id: string, epoch: string, signal?: AbortSignal) {
  return json<ShareState>(sharePath(id), {
    headers: epochHeaders(epoch),
    signal,
  });
}

export async function manageShare(
  id: string,
  epoch: string,
  operation: ShareOperation,
) {
  const init = withJson({
    ...operation,
    request_id: operation.request_id ?? crypto.randomUUID(),
  });
  const next = await json<ShareState>(sharePath(id), {
    ...init,
    headers: { ...init.headers, ...epochHeaders(epoch) },
  });
  const previous = BigInt(operation.expected_version);
  // Revocation remains valid at the terminal version without overflowing it.
  const expected = operation.action === "revoke" && previous === maxCounter
    ? maxCounter
    : previous + 1n;
  if (
    next?.note_id !== id ||
    !decimal(next.note_rev) ||
    !decimal(next.version) ||
    BigInt(next.version) !== expected ||
    (operation.action === "revoke"
      ? next.share !== null
      : typeof next.share?.url !== "string" || !next.share.url)
  ) {
    throw new ApiError("INVALID_WRITE_RESPONSE", 502, true);
  }
  return next;
}

export async function listShares(epoch: string, signal?: AbortSignal) {
  return (
    await json<{ shares: ShareState[] }>("/v1/shares", {
      headers: epochHeaders(epoch),
      signal,
    })
  ).shares;
}

export async function subscribe(
  onSignal: (signal: { epoch: string; head_seq: string }) => void,
  signal: AbortSignal,
) {
  const binding = tag;
  const response = await request(
    "/v1/events",
    { headers: { Accept: "text/event-stream" }, signal },
    binding,
  );
  if (
    !response.body ||
    !response.headers.get("Content-Type")?.startsWith("text/event-stream")
  ) {
    throw new ApiError("INVALID_EVENT_RESPONSE", 502, true);
  }
  const decoder = new TextDecoder();
  const reader = response.body.getReader();
  let pending = "";
  try {
    for (;;) {
      const { done, value } = await reader.read();
      if (done || signal.aborted || tag !== binding) break;
      pending += decoder.decode(value, { stream: true });
      let separator: RegExpExecArray | null;
      while ((separator = /\r?\n\r?\n/.exec(pending))) {
        const frame = pending.slice(0, separator.index);
        pending = pending.slice(separator.index + separator[0].length);
        const lines = frame.split(/\r?\n/);
        if (!lines.includes("event: sync")) continue;
        const body = lines
          .filter((line) => line.startsWith("data: "))
          .map((line) => line.slice(6))
          .join("\n");
        const event = JSON.parse(body) as { epoch: string; head_seq: string };
        if (typeof event.epoch === "string" && /^\d+$/.test(event.head_seq))
          onSignal(event);
      }
      if (pending.length > 8192)
        throw new ApiError("INVALID_EVENT_RESPONSE", 502, true);
    }
  } finally {
    await reader.cancel().catch(() => undefined);
    reader.releaseLock();
  }
}
