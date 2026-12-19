package app.djhx.memo

import android.net.Uri
import android.os.SystemClock
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import org.json.JSONObject
import java.util.UUID

/** Owns the editor buffer, its core generation, and asynchronous editor requests. */
internal class MemoEditor(
    private val gateway: CoreBridge,
    private val coroutines: CoroutineScope,
    private val state: () -> JSONObject,
    private val currentProfileId: () -> String,
    private val loadNotes: suspend () -> Unit,
    private val showText: (Int) -> Unit,
    private val notify: (UiText) -> Unit,
    private val report: (Throwable) -> Unit,
) {
    var selected by mutableStateOf<JSONObject?>(null)
        private set
    var editorOpen by mutableStateOf(false)
        private set
    var content by mutableStateOf("")
        private set
    var pending by mutableStateOf(false)
        private set
    var localStatus by mutableStateOf(UiText(R.string.save_idle))
        private set
    var findOpen by mutableStateOf(false)
        private set
    var findQuery by mutableStateOf("")
        private set
    private val saveMutex = Mutex()
    private var saveJob: Job? = null
    private var firstUncommittedAt = 0L
    private val documentId = androidx.compose.runtime.mutableLongStateOf(0L)
    var document: Long
        get() = documentId.longValue
        private set(value) {
            documentId.longValue = value
            inserted = null
        }

    var revision = 0L
        private set(value) {
            field = value
            inserted = null
        }

    // UI snapshots may follow only the explicit success of their own pending edit.
    // A later refresh with identical text cannot manufacture a local commit receipt.
    var committed by mutableStateOf<LocalEditReceipt?>(null)
        private set
    private var compositionActive = false

    private var editorProfileId = "local"
    private var requestId = UUID.randomUUID().toString()
    private var creationContent: String? = null
    private var largeNoteNotified = false
    private val observedRedirects = mutableMapOf<String, String>()

    val composingText: Boolean get() = compositionActive

    fun composing(active: Boolean) {
        compositionActive = active
    }

    var headings by mutableStateOf(emptyList<OutlineHeading>())
        private set
    var outlineTarget by mutableStateOf<MemoModel.OutlineTarget?>(null)
        private set
    private var outlineRevision = 0L
    private var outlineSerial = 0L
    private var outlineJob: Job? = null

    /** 防抖解析标题目录（Dispatchers.Default + 版本号作废），大笔记不逐事件重解析。 */
    fun refreshOutline() {
        outlineJob?.cancel()
        val request = ++outlineRevision
        outlineJob = coroutines.launch {
            delay(120)
            val noteId = selected?.optString("id")
            val source = content
            val parsed = withContext(Dispatchers.Default) { MarkdownSafety.headings(source) }
            if (request == outlineRevision && selected?.optString("id") == noteId) headings = parsed
        }
    }

    /** 由底部弹层点击触发：把逻辑行换算为字符偏移，供源码编辑区滚动定位。 */
    fun requestOutlineJump(line: Int) {
        val note = selected ?: return
        val offset = content.split('\n').take(line).sumOf { it.length + 1 }.coerceAtMost(content.length)
        outlineTarget = MemoModel.OutlineTarget(offset, ++outlineSerial, note.getString("id"))
    }

    fun consumeOutlineTarget() { outlineTarget = null }

    fun edit(text: String) {
        if (selected?.optBoolean("deleted") == true || state().optJSONObject("profile")?.optBoolean("read_only") == true) return
        if (text == content) return
        content = text.replace("\r\n", "\n").replace('\r', '\n')
        revision++
        if (!pending) firstUncommittedAt = SystemClock.elapsedRealtime()
        pending = true
        localStatus = UiText(R.string.save_pending)
        noteLargeNoteIfNeeded()
        refreshOutline()
        scheduleSave()
    }

    /** 大笔记降级只在首个超过阈值时给出一次轻量提示，不重复弹框。 */
    private fun noteLargeNoteIfNeeded() {
        if (largeNoteNotified) return
        if (isLargeNote(content)) {
            largeNoteNotified = true
            notify(UiText(R.string.large_note_simplified))
        }
    }

    private fun scheduleSave() {
        saveJob?.cancel()
        val remaining = (1000L - (SystemClock.elapsedRealtime() - firstUncommittedAt)).coerceAtLeast(0)
        saveJob = coroutines.launch {
            delay(minOf(300L, remaining))
            saveJob = null
            flush()
        }
    }

    /** 只在事务成功后更新 saved 状态；调用期间的新输入留在缓冲中继续保存。 */
    suspend fun flush(): Boolean = saveMutex.withLock {
        if (!pending) return@withLock true
        if (selected?.optString("purge_state") == "purged") {
            localStatus = UiText(R.string.save_failed)
            showText(R.string.note_purged)
            return@withLock false
        }
        runMemoOperation {
            while (pending) {
                if (selected == null && creationContent == null && content.isBlank()) {
                    pending = false
                    localStatus = UiText(R.string.save_blank)
                    return@withLock true
                }
                val text = content
                val committingRevision = revision
                val current = selected
                val result = if (current == null) {
                    // 原创建可能已经提交但回包未知。同 request_id 重试必须保留首次创建内容，
                    // 取得原 Note 后再按 generation 提交所有续写，包括用户清空正文的情况。
                    if (creationContent == null) creationContent = text
                    gateway.obj(
                        "create",
                        "profile_id" to editorProfileId,
                        "content" to creationContent,
                        "request_id" to requestId
                    )
                } else {
                    gateway.obj(
                        "save",
                        "profile_id" to editorProfileId,
                        "id" to current.getString("id"),
                        "expected_generation" to current.getString("generation"),
                        "content" to text
                    )
                }
                if (selected?.optString("purge_state") == "purged") throw CoreFailure("NOTE_PURGED", "")
                selected = result
                if (revision == committingRevision && result.optString("content") == text) {
                    committed = LocalEditReceipt(
                        document, committingRevision, result.optString("id"), result.optString("generation")
                    )
                    pending = false
                    localStatus = UiText(R.string.save_success)
                } else {
                    localStatus = UiText(R.string.save_pending)
                }
            }
            runCatching { loadNotes() }.onFailure {
                if (it is kotlinx.coroutines.CancellationException) throw it
                report(it)
            }
            true
        }.getOrElse { error ->
            localStatus = UiText(R.string.save_failed)
            report(error)
            false
        }
    }

    private fun canRefreshEditor() = !pending && !compositionActive

    /** Follow only redirects that still belong to the editor and the current state request. */
    suspend fun followRedirects(redirects: JSONObject?, stillCurrent: () -> Boolean) {
        redirects?.keys()?.forEach { source ->
            val target = redirects.optString(source)
            val key = "${currentProfileId()}:$source"
            if (observedRedirects[key] == target) return@forEach
            if (selected?.optString("id") != source || currentProfileId() != editorProfileId) {
                observedRedirects[key] = target
                return@forEach
            }
            // 输入法组合期间不改变正文或保存基准，也不提前消费映射。
            if (compositionActive) return@forEach
            // 核心使用原 id + 原 generation 判断可否继续写入副本；目标已有独立更新时拒绝。
            // flush 自己持有 saveMutex，必须在锁外调用，不能从目标读取新 generation 后覆盖旧缓冲。
            if (pending && !flush()) return@forEach
            if (!canRefreshEditor()) return@forEach
            saveMutex.withLock {
                if (!canRefreshEditor()) return@withLock
                val currentId = selected?.optString("id")
                if (currentId != source && currentId != target) return@withLock
                val currentRevision = revision
                val fresh = gateway.obj("get", "profile_id" to editorProfileId, "id" to target)
                if (!stillCurrent()) return@withLock
                if (canRefreshEditor() && revision == currentRevision && selected?.optString("id") == currentId) {
                    selected = fresh
                    content = fresh.optString("content")
                    if (currentId != target) document++
                    observedRedirects[key] = target
                }
            }
        }
    }

    suspend fun refreshSelected(stillCurrent: () -> Boolean) {
        val currentId = selected?.optString("id") ?: return
        val profileId = editorProfileId
        if (currentProfileId() != profileId) return
        val currentRevision = revision
        val fresh = gateway.obj("get", "profile_id" to profileId, "id" to currentId)
        // Equal note IDs in different profiles do not identify the same note.
        // A permanent deletion bypasses the input revision barrier, but never this ownership check.
        if (!stillCurrent()) return
        if (editorProfileId != profileId || currentProfileId() != profileId || selected?.optString("id") != currentId) return
        if (fresh.optString("purge_state") == "purged") {
            selected = fresh
            saveJob?.cancel()
            saveJob = null
            if (pending || compositionActive) {
                localStatus = UiText(R.string.save_failed)
                showText(R.string.note_purged)
            } else {
                content = ""
            }
        } else if (canRefreshEditor() && revision == currentRevision) {
            selected = fresh
            content = fresh.optString("content")
            refreshOutline()
        }
    }

    fun openFind() {
        findOpen = true
    }

    fun closeFind() {
        findOpen = false
        findQuery = ""
    }

    fun updateFindQuery(value: String) {
        findQuery = value
    }

    fun closeNote() {
        editorOpen = false
        selected = null
        content = ""
    }

    fun closeEditor() {
        editorOpen = false
        closeFind()
    }

    fun reset() {
        closeNote()
        pending = false
        creationContent = null
        closeFind()
        compositionActive = false
        largeNoteNotified = false
        headings = emptyList()
        outlineTarget = null
        outlineJob?.cancel()
        outlineJob = null
        revision++
    }

    fun newDraft() {
        document++
        selected = null
        content = ""
        requestId = UUID.randomUUID().toString()
        creationContent = null
        editorProfileId = currentProfileId()
        editorOpen = true
        closeFind()
        localStatus = UiText(R.string.save_blank)
        revision++
        largeNoteNotified = false
        refreshOutline()
    }

    suspend fun openNote(noteId: String, profile: String, term: String? = null) {
        editorProfileId = profile
        selected = gateway.obj("get", "profile_id" to profile, "id" to noteId)
        document++
        content = selected!!.optString("content")
        editorOpen = true
        if (term == null) closeFind()
        localStatus = UiText(R.string.save_success)
        revision++
        largeNoteNotified = false
        noteLargeNoteIfNeeded()
        refreshOutline()
        if (term != null) {
            findQuery = term
            findOpen = true
        }
    }

    fun acceptImportedNote(note: JSONObject, profile: String, incoming: IncomingTarget? = null) {
        val initialize = incoming != null && incoming.mode != IncomingMode.CURSOR
        if (incoming == null || initialize) document++
        selected = note
        content = note.getString("content")
        editorProfileId = profile
        editorOpen = true
        revision++
        if (incoming != null) inserted = ImageInsertion(incoming.before, content, incoming.selection, initialize)
        pending = false
        creationContent = null
        closeFind()
        localStatus = UiText(R.string.save_success)
    }

    suspend fun copyAsNewNote() {
        val text = content
        val saved = gateway.obj(
            "create",
            "profile_id" to currentProfileId(),
            "content" to text,
            "request_id" to UUID.randomUUID().toString()
        )
        document++
        selected = saved
        editorProfileId = currentProfileId()
        pending = false
        localStatus = UiText(R.string.save_new)
        loadNotes()
    }

    suspend fun restoreSelected() {
        if (!flush()) return
        val current = selected ?: return
        gateway.obj(
            "set_deleted",
            "profile_id" to editorProfileId,
            "id" to current.getString("id"),
            "expected_generation" to current.getString("generation"),
            "deleted" to false,
        )
        closeNote()
        loadNotes()
    }

    suspend fun toggleTask(line: Int) {
        if (!flush()) return
        val current = selected ?: return
        val next = gateway.obj(
            "toggle_task",
            "profile_id" to editorProfileId,
            "id" to current.getString("id"),
            "expected_generation" to current.getString("generation"),
            "line" to line,
        )
        val previous = content
        revision++
        selected = next
        content = next.getString("content")
        if (content.length == previous.length) {
            val index = previous.commonPrefixWith(content).length
            if (index < previous.length) inserted = ImageInsertion(previous, content, ImageSelection(index, index + 1))
        }
        localStatus = UiText(R.string.save_success)
        refreshOutline()
        loadNotes()
    }

    var imageEdit by mutableStateOf<ImageEdit?>(null)
        private set
    val hasImageEdit: Boolean get() = imageEdit != null
    val currentEditor: Boolean get() = editorOpen && editorProfileId == currentProfileId()
    internal val canInsertImage: Boolean get() = gateway is CoreGateway && currentEditor &&
        state().optJSONObject("attachments")?.optBoolean("insert") == true && selected?.optBoolean("deleted") != true

    private fun imageEditorMatches(captured: Long): Boolean = canInsertImage && !compositionActive && revision == captured

    suspend fun beginImage(selection: ImageSelection?, pasted: Uri?, launch: (String) -> Unit) {
        if (!canInsertImage || imageEdit != null) return
        if (compositionActive) {
            showText(R.string.finish_composition)
            return
        }
        val operation = prepareImageEdit(selection) ?: return
        if (pasted != null) {
            applyImage(operation, ImageSource.Picked(pasted))
        } else {
            imageEdit = operation
            runCatching { launch(operation.token) }.onFailure { error ->
                if (error is Exception) imageEdit = null
            }.getOrThrow()
        }
    }

    private suspend fun prepareImageEdit(selection: ImageSelection?): ImageEdit? {
        // A missing view selection is only safe for a still-empty draft.
        val range = selection ?: if (content.isEmpty()) ImageSelection(0, 0) else return null
        val profileId = currentProfileId()
        val source = content
        val captured = revision
        val start = imageByteOffset(source, range.start)
        val end = imageByteOffset(source, range.end)
        if (start == null || end == null || end < start) {
            showText(R.string.image_position_failed)
            return null
        }
        if (!flush() || !imageEditorMatches(captured) || profileId != currentProfileId()) return null
        val anchor = gateway.obj("attachment_editor_anchor", "profile_id" to profileId)
        if (!imageEditorMatches(captured)) return null
        val request = anchor.put("profile_id", profileId).put("request_id", UUID.randomUUID().toString())
            .put("source", source).put("start", start).put("end", end)
            .put("id", selected?.optString("id") ?: JSONObject.NULL)
            .put("expected_generation", selected?.optString("generation") ?: JSONObject.NULL)
        return ImageEdit(captured, request, range)
    }

    private var inserted: ImageInsertion? = null

    fun takeInsertion(): ImageInsertion? = inserted.also { inserted = null }

    fun takeImageEdit(token: String, image: ImageSource?, waitMessage: Int?): ImageEdit? {
        val operation = imageEdit?.takeIf { it.token == token } ?: return null
        // A queued photo click must not consume a stale or temporarily blocked frame.
        if (image is ImageSource.Capture && !image.canConfirm(operation.shot, waitMessage)) return null
        operation.shot = null
        imageEdit = null
        return operation
    }

    suspend fun applyImage(operation: ImageEdit, image: ImageSource) {
        val native = gateway as? CoreGateway ?: return
        val request = operation.request
        val sameProfile = currentProfileId() == request.optString("profile_id")
        val stillSaved = !pending && operation.matchesSavedNote(selected)
        if (!sameProfile || !stillSaved || !imageEditorMatches(operation.revision)) {
            showText(R.string.image_position_failed)
            return
        }
        val result = try {
            native.insertImage(request, image)
        } catch (error: CoreFailure) {
            val receipt = gateway.obj(
                "local_image_receipt",
                "profile_id" to request.getString("profile_id"),
                "selection_revision" to request.getString("selection_revision"),
                "request_id" to operation.token
            )
            if (!receipt.optBoolean("committed")) throw error
            receipt
        }
        val note = result.optJSONObject("note") ?: throw CoreFailure("LOCAL_GENERATION_CONFLICT", "")
        if (revision != operation.revision || !canInsertImage) return
        selected = note
        content = note.getString("content")
        revision++
        inserted = ImageInsertion(request.getString("source"), content, operation.range)
        pending = false
        firstUncommittedAt = 0
        localStatus = UiText(R.string.save_success)
        refreshOutline()
        noteLargeNoteIfNeeded()
        if (result.optBoolean("may_shift_color")) notify(UiText(R.string.image_color_warning))
        loadNotes()
    }
}
