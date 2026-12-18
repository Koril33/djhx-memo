package app.djhx.memo

import org.json.JSONObject

internal enum class IncomingMode { NEW, CURSOR, APPEND }

internal data class IncomingTarget(
    val profile: String,
    val selectionRevision: String?,
    val mode: IncomingMode,
    val document: Long,
    val before: String,
    val selection: ImageSelection,
    val id: String?,
    val generation: String?,
)

internal data class SharedEdit(val body: String, val start: Int, val end: Int)

private fun paragraphGap(before: String): String = when {
    before.isEmpty() || before.endsWith("\n\n") -> ""
    before.endsWith('\n') -> "\n"
    else -> "\n\n"
}

/** Text and caption are frozen before entering the core image transaction. */
internal fun sharedEdit(
    before: String,
    range: ImageSelection,
    caption: String,
    append: Boolean,
    withImages: Boolean
): SharedEdit {
    require(range.start <= range.end)
    require(imageByteOffset(before, range.start) != null && imageByteOffset(before, range.end) != null)
    val prefix = before.substring(0, range.start)
    val separate = if ((append || withImages) && caption.isNotEmpty()) paragraphGap(prefix) else ""
    val source = if (withImages && caption.isEmpty()) {
        before
    } else {
        before.replaceRange(
            range.start,
            range.end,
            separate + caption
        )
    }
    require(source.toByteArray().size <= 1024 * 1024)
    val start = range.start + separate.length + caption.length
    val end = if (withImages && caption.isEmpty()) range.end else start
    return SharedEdit(
        source,
        requireNotNull(imageByteOffset(source, start)),
        requireNotNull(imageByteOffset(source, end))
    )
}

internal suspend fun CoreBridge.insertShare(
    share: IncomingShare,
    target: IncomingTarget,
    selectionRevision: String?,
): JSONObject {
    val mode = target.mode
    val edit =
        sharedEdit(
            target.before,
            target.selection,
            share.caption,
            mode == IncomingMode.APPEND,
            share.images.isNotEmpty()
        )
    val profile = target.profile
    if (share.images.isEmpty()) {
        return if (target.id == null) {
            obj("create", "profile_id" to profile, "content" to edit.body, "request_id" to share.id)
        } else {
            obj(
                "save",
                "profile_id" to profile,
                "id" to target.id,
                "expected_generation" to target.generation,
                "content" to edit.body
            )
        }
    }
    val native = this as CoreGateway
    val request = obj("attachment_editor_anchor", "profile_id" to profile)
    require(selectionRevision != null && request.optString("selection_revision") == selectionRevision)
    request.put("profile_id", profile).put("request_id", share.id)
        .put("source", edit.body).put("start", edit.start).put("end", edit.end)
        .put("id", target.id ?: JSONObject.NULL)
        .put("expected_generation", target.generation ?: JSONObject.NULL)
    val result = try {
        native.insertImage(request, ImageSource.Received(share.images))
    } catch (failure: CoreFailure) {
        val receipt = obj(
            "local_image_receipt",
            "profile_id" to profile,
            "selection_revision" to selectionRevision,
            "request_id" to share.id
        )
        if (!receipt.optBoolean("committed")) throw failure
        receipt
    }
    return result.optJSONObject("note") ?: throw CoreFailure("LOCAL_GENERATION_CONFLICT", "")
}

internal fun MemoModel.acceptsIncoming(): Boolean {
    val owner = state.optJSONObject("profile") ?: return false
    val auth = state.optJSONObject("sync")?.optString("state")
    val writable = !owner.optBoolean("read_only") && owner.optString("kind") != "recovery"
    return writable && auth !in listOf("auth_required", "recovery_required") && bootstrap == null
}
