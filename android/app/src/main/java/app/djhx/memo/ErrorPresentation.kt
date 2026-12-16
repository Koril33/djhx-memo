package app.djhx.memo

/** 仅按稳定错误码选择固定翻译，绝不显示服务器原始错误或用户凭据。 */
private val importErrors = mapOf(
    "IMPORT_INVALID_FILE" to R.string.import_invalid,
    "IMPORT_INVALID_ENCODING" to R.string.import_invalid,
    "IMPORT_EMPTY" to R.string.import_empty,
    "IMPORT_READ_FAILED" to R.string.import_read_failed
)
private val attachmentErrors = mapOf(
    "ATTACHMENT_BATCH_LIMIT" to R.string.image_batch_limit,
    "ATTACHMENT_PENDING_LIMIT" to R.string.image_pending_limit,
    "ATTACHMENT_READ_FAILED" to R.string.image_read_failed,
    "ATTACHMENT_INPUT_TOO_LARGE" to R.string.image_input_too_large,
    "ATTACHMENT_UNSUPPORTED_FORMAT" to R.string.image_format_failed,
    "ATTACHMENT_ANIMATED_UNSUPPORTED" to R.string.image_format_failed,
    "ATTACHMENT_DECODE_BUDGET_EXCEEDED" to R.string.image_resize_needed,
    "ATTACHMENT_OUTPUT_TOO_LARGE" to R.string.image_resize_needed,
    "ATTACHMENT_REFERENCE_LIMIT" to R.string.image_reference_limit,
    "ATTACHMENT_DECODE_FAILED" to R.string.image_read_failed,
    "ATTACHMENT_ENCODE_FAILED" to R.string.image_read_failed,
    "ATTACHMENT_BUSY" to R.string.image_busy,
    "SEARCH_INDEX_NOT_READY" to R.string.search_index_building
)
private val shareErrors = mapOf(
    "SHARE_STATE_CHANGED" to R.string.share_changed,
    "SHARE_NOTE_UNAVAILABLE" to R.string.share_unavailable,
    "SHARE_SYNC_PENDING" to R.string.share_pending,
    "SHARE_LIMIT_REACHED" to R.string.share_limit
)
private val storageErrors = mapOf(
    "STORAGE_RECOVERY_REQUIRED" to R.string.storage_recovery_required,
    "STORAGE_OWNERSHIP_MISMATCH" to R.string.storage_recovery_required
)
internal fun errorResource(code: String?): Int =
    importErrors[code] ?: attachmentErrors[code] ?: shareErrors[code] ?: storageErrors[code] ?: coreErrorResource(code)
private fun coreErrorResource(code: String?): Int = when (code) {
    "NOTE_PURGED" -> R.string.note_purged
    "PURGE_PENDING" -> R.string.purge_pending
    "PURGE_CONFLICT" -> R.string.purge_rejected
    "AUTH_INVALID_CREDENTIALS" -> R.string.error_auth_invalid
    "AUTH_REQUIRED" -> R.string.error_auth_required
    "INVITE_INVALID" -> R.string.error_invite
    "USERNAME_TAKEN" -> R.string.error_username_taken
    "RATE_LIMITED" -> R.string.error_rate_limited
    "DEVICE_ID_UNAVAILABLE" -> R.string.error_device_id
    "SYNC_EPOCH_MISMATCH", "RECOVERY_REQUIRED" -> R.string.error_recovery
    "CURSOR_INVALID" -> R.string.error_cursor
    "PROTOCOL_UNSUPPORTED" -> R.string.error_protocol
    "INVALID_REQUEST" -> R.string.error_request
    "NETWORK_UNAVAILABLE" -> R.string.error_network
    "LOCAL_STORAGE_FAILED" -> R.string.error_storage
    "LOCAL_SCHEMA_TOO_NEW" -> R.string.error_schema
    "NOT_FOUND" -> R.string.error_not_found
    "LOCAL_GENERATION_CONFLICT" -> R.string.error_generation
    "SESSION_CHANGED", "PROFILE_CHANGED" -> R.string.error_session
    "NOTE_TOO_LARGE" -> R.string.error_note_large
    "SERVER_BUSY" -> R.string.error_server
    "EXPORT_FAILED", "EXPORT_WRITE_FAILED" -> R.string.error_export
    else -> R.string.operation_failed
}
