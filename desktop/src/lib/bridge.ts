import { invoke } from '@tauri-apps/api/core';
import { createTranslator, LocalizedError, type Language, type MessageKey } from './i18n';
import type { CoreError, Request } from './types';

export class InvokeError extends Error {
  constructor(public readonly detail: CoreError) {
    super(detail.message);
  }
}
export async function call<T>(request: Request): Promise<T> {
  const raw = await invoke<string>('core_invoke', { requestJson: JSON.stringify(request) });
  return decodeCore<T>(raw);
}
export function decodeCore<T>(raw: string): T {
  const result = JSON.parse(raw) as { ok: boolean; data: T; error: CoreError };
  if (!result.ok) throw new InvokeError(result.error);
  return result.data;
}
const errorKeys: Record<string, MessageKey> = {
  ATTACHMENT_BATCH_LIMIT: 'imageBatchLimit',
  STORAGE_OWNERSHIP_MISMATCH: 'storageOwnership',
  STORAGE_RECOVERY_REQUIRED: 'storageRecovery',
  IME_COMPOSING: 'finishComposition',
  DEVICE_NOT_REVOKED: 'deviceNotRevoked',
  ATTACHMENT_UNSUPPORTED_FORMAT: 'attachmentFormat',
  ATTACHMENT_ANIMATED_UNSUPPORTED: 'attachmentFormat',
  ATTACHMENT_DECODE_FAILED: 'attachmentReadFailed',
  ATTACHMENT_READ_FAILED: 'attachmentReadFailed',
  ATTACHMENT_INPUT_TOO_LARGE: 'attachmentResize',
  ATTACHMENT_OUTPUT_TOO_LARGE: 'attachmentResize',
  ATTACHMENT_DECODE_BUDGET_EXCEEDED: 'attachmentResize',
  ATTACHMENT_INVALID_POSITION: 'attachmentPosition',
  ATTACHMENT_REFERENCE_LIMIT: 'attachmentLimit',
  ATTACHMENT_PENDING_LIMIT: 'attachmentPendingLimit',
  ATTACHMENT_BUSY: 'errorBusy',
  ATTACHMENTS_NOT_AVAILABLE: 'attachmentUnavailable',
  ATTACHMENT_UNAVAILABLE: 'attachmentUnavailable',
  SEARCH_INDEX_NOT_READY: 'searchIndexNotReady',
  IMPORT_INVALID_FILE: 'importInvalid',
  IMPORT_INVALID_ENCODING: 'importInvalid',
  IMPORT_EMPTY: 'importEmpty',
  IMPORT_READ_FAILED: 'importReadFailed',
  NOTE_PURGED: 'notePurged',
  PURGE_PENDING: 'purgePending',
  PURGE_CONFLICT: 'purgeRejected',
  AUTH_INVALID_CREDENTIALS: 'errorAuth',
  AUTH_REQUIRED: 'errorAuthRequired',
  INVITE_INVALID: 'errorInvite',
  USERNAME_TAKEN: 'errorUsername',
  RATE_LIMITED: 'errorRate',
  DEVICE_ID_UNAVAILABLE: 'errorDevice',
  SYNC_EPOCH_MISMATCH: 'errorRecovery',
  RECOVERY_REQUIRED: 'errorRecovery',
  CURSOR_INVALID: 'errorCursor',
  PROTOCOL_UNSUPPORTED: 'errorProtocol',
  INVALID_REQUEST: 'errorInvalid',
  LOCAL_SCHEMA_TOO_NEW: 'errorSchema',
  NOT_FOUND: 'errorMissing',
  NETWORK_UNAVAILABLE: 'errorNetwork',
  SERVER_BUSY: 'errorBusy',
  NOTE_TOO_LARGE: 'errorLarge',
  LOCAL_GENERATION_CONFLICT: 'errorGeneration',
  PROFILE_CHANGED: 'errorSession',
  SESSION_CHANGED: 'errorSession',
  SHARE_STATE_CHANGED: 'shareChanged',
  SHARE_NOTE_UNAVAILABLE: 'shareUnavailable',
  SHARE_SYNC_PENDING: 'sharePending',
  SHARE_LIMIT_REACHED: 'shareLimit',
  EXPORT_FAILED: 'errorExport',
};
// Native commands expose fixed safe messages. Translate the known surface and never display
// arbitrary native/server error payloads, which could contain user data or untranslated text.
const nativeErrorKeys: Record<string, MessageKey> = {
  ATTACHMENT_INPUT_TOO_LARGE: 'attachmentResize',
  ATTACHMENT_BATCH_LIMIT: 'imageBatchLimit',
  STORAGE_OWNERSHIP_MISMATCH: 'storageOwnership',
  STORAGE_RECOVERY_REQUIRED: 'storageRecovery',
  ATTACHMENT_READ_FAILED: 'attachmentReadFailed',
  ATTACHMENT_UNAVAILABLE: 'attachmentUnavailable',
  IMPORT_READ_FAILED: 'importReadFailed',
  NOTE_TOO_LARGE: 'errorLarge',
  '回收站笔记需先恢复才能编辑。': 'errorDeleted',
  '目标文件已存在，请使用新的文件名；已有文件未改动。': 'errorFileExists',
  '没有权限写入所选目录，请重新选择。': 'errorPermission',
  '请选择有效的导出目录。': 'errorLocalPath',
  '请选择本地文件路径。': 'errorLocalPath',
  '无法打开系统浏览器。': 'errorBrowser',
  '仅允许打开 HTTP 或 HTTPS 链接。': 'errorLink',
  '窗口操作未完成。': 'errorWindow',
  '窗口操作已过期。': 'errorWindow',
  '窗口隐藏失败。': 'errorWindow',
  '导出文件写入失败，请检查磁盘空间及目录是否支持原子创建。': 'errorExport',
  '无法创建导出文件。': 'errorExport',
  '导出响应无效。': 'errorExport',
  '核心导出失败。': 'errorExport',
  '导出内容缺失。': 'errorExport',
  '导出内容无效。': 'errorExport',
  '导出任务未完成。': 'errorExport',
  '救援导出未完成。': 'errorExport',
};
const storageMessages = {
  busy: 'storageBusy',
  permission: 'storagePermission',
  full: 'storageFull',
  corrupt: 'storageCorrupt',
  io: 'storageIo',
  database: 'storageDatabase',
} as const satisfies Record<string, MessageKey>;

interface ErrorMessage {
  key: MessageKey;
  code?: string;
}

function coreMessage({ code, storage_cause: cause }: CoreError): ErrorMessage | null {
  if (code === 'LOCAL_STORAGE_FAILED') {
    const key =
      typeof cause === 'string' && Object.hasOwn(storageMessages, cause)
        ? storageMessages[cause as keyof typeof storageMessages]
        : 'errorStorage';
    return { key, code };
  }
  return typeof code === 'string' && Object.hasOwn(errorKeys, code)
    ? { key: errorKeys[code], code }
    : null;
}

/** Only fixed translation keys and allowlisted codes may outlive a failed request. */
export function fixedErrorMessage(error: unknown): ErrorMessage | null {
  if (error instanceof InvokeError) return coreMessage(error.detail);
  if (error instanceof LocalizedError) return { key: error.key };
  const message = typeof error === 'string' ? error : error instanceof Error ? error.message : '';
  return Object.hasOwn(nativeErrorKeys, message) ? { key: nativeErrorKeys[message] } : null;
}

export function errorMessageText(message: ErrorMessage | null, language: Language): string {
  const t = createTranslator(language);
  if (!message) return t('genericError');
  return message.code ? `${t(message.key)} (${message.code})` : t(message.key);
}

export function coreErrorText(error: CoreError, language: Language): string {
  return errorMessageText(coreMessage(error), language);
}
export function errorText(error: unknown, language: Language = 'zh-CN'): string {
  return errorMessageText(fixedErrorMessage(error), language);
}
export const native = invoke;

/** Only an explicit native approval may authorize a removal. IPC errors propagate to the row. */
export async function confirmSettingsRemoval(
  action: 'backup_schedule' | 'revoked_device',
): Promise<boolean> {
  return (await native<unknown>('confirm_settings_removal', { action })) === true;
}
