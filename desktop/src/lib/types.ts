export interface CoreError {
  code: string;
  message: string;
  retryable: boolean;
  storage_cause?: string;
}
export interface Conflict {
  source_note_id: string;
  source_device_id: string;
  source_device_name: string;
  source_op_id: string;
  reason: 'stale_edit' | 'stale_delete' | 'edit_after_delete';
  detected_at: string;
}
export interface Note {
  id: string;
  content: string;
  title: string;
  generation: string;
  deleted: boolean;
  purge_state?: 'none' | 'pending' | 'rejected' | 'purged';
  created_at: string;
  updated_at: string;
  conflict: Conflict | null;
  save_state: string;
  sync_state: string;
  redirected_from?: string;
}
export interface Profile {
  id: string;
  kind: 'local' | 'account' | 'recovery';
  label: string;
  server_url: string | null;
  user_id: string | null;
  username: string | null;
  device_id: string | null;
  read_only: boolean;
}
export interface SyncInfo {
  state:
    | 'local'
    | 'pending'
    | 'syncing'
    | 'synced'
    | 'offline'
    | 'auth_required'
    | 'recovery_required'
    | 'error';
  pending: number;
  last_success: string | null;
  error: CoreError | null;
  bootstrap?: {
    mode: 'snapshot' | 'legacy_pull' | null;
    phase: 'preparing' | 'downloading' | 'catching_up' | 'retry_wait' | 'paused' | 'failed';
  };
}
export interface AppState {
  profile: Profile;
  profiles: Profile[];
  event_seq: string;
  sync: SyncInfo;
  share_session?: string | null;
  share_manage_only?: boolean;
  attachments?: {
    insert: boolean;
    revision: string;
    selection_revision?: string;
    uploads?: number;
    downloads?: number;
    stalled?: number;
    local_only?: number;
  };
  credential_persistent: boolean;
  local_import_count: number;
  redirects?: Record<string, string>;
}
export interface ShareState {
  note_id: string;
  note_rev: string;
  version: string;
  share: { url: string; created_at: string; expires_at: string } | null;
}
export interface ShareTarget {
  profile: string;
  session: string;
  note?: Pick<Note, 'id' | 'generation' | 'title'>;
}
export interface Device {
  id: string;
  name: string;
  created_at: string;
  last_seen_at: string | null;
  expires_at: string;
  revoked_at: string | null;
  can_remove?: boolean;
  current: boolean;
}
export interface RuntimeInfo {
  tray_available: boolean;
  debug_http: boolean;
  linux: boolean;
  version: string;
}
export type Request = { action: string; [key: string]: unknown };
export type CoreCall = <T>(request: Request) => Promise<T>;

export interface SearchSegment {
  text: string;
  hit: boolean;
}
export interface SearchHit {
  note_id: string;
  profile_id: string;
  space_kind: 'local' | 'account';
  deleted: boolean;
  title: string;
  title_segments: SearchSegment[];
  snippet: string;
  segments: SearchSegment[];
  hit_count: number;
  score: number;
  updated_at: string;
  generation: string;
}
export interface SearchResult {
  hits: SearchHit[];
  truncated: boolean;
}
/** The imperative find surface Editor.svelte exposes to App.svelte. */
export interface EditorFindApi {
  open: (replace?: boolean) => void;
  run: (query: string) => void;
  focus: () => void;
}
