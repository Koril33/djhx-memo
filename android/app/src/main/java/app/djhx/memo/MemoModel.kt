package app.djhx.memo

import android.app.Application
import android.net.Uri
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject

/** UI 的未提交编辑缓冲。generation 来自 core；UI 不决定同步版本或冲突。 */
// 此处是 UI 错误边界，保留缓冲并只显示脱敏消息；协程取消仍向上抛出。
@Suppress("TooGenericExceptionCaught", "TooManyFunctions", "SwallowedException")
class MemoModel(application: Application, internal val gateway: CoreBridge) : AndroidViewModel(application) {
    constructor(application: Application) : this(application, (application as MemoApplication).gateway)

    internal fun shareBinding(): ShareBinding? =
        state.nullableString("share_session")?.let { ShareBinding(currentProfileId(), it) }

    internal val shareGateway = ShareGateway(gateway)

    var state by mutableStateOf(JSONObject())
        private set
    var notes by mutableStateOf(emptyList<JSONObject>())
        private set
    private val editor = MemoEditor(
        gateway,
        viewModelScope,
        { state },
        ::currentProfileId,
        ::loadNotes,
        ::reportText,
        { actionNotice = it },
        ::report,
    )
    val selected: JSONObject? get() = editor.selected
    internal val document: Long get() = editor.document
    internal val editorRevision: Long get() = editor.revision
    internal val committedEdit: LocalEditReceipt? get() = editor.committed
    val editorOpen: Boolean get() = editor.editorOpen
    val content: String get() = editor.content
    val pending: Boolean get() = editor.pending
    val localStatus: UiText get() = editor.localStatus
    var message by mutableStateOf<UiText?>(null)
        private set
    var query by mutableStateOf("")
        private set
    private val globalSearch = MemoSearch(application, gateway, viewModelScope, { state }, ::currentProfileId)
    val searchQuery: String get() = globalSearch.searchQuery
    val searchHits: List<JSONObject> get() = globalSearch.searchHits
    val searchTruncated: Boolean get() = globalSearch.searchTruncated
    val searchSources: Map<String, String> get() = globalSearch.searchSources
    val searchError: Boolean get() = globalSearch.searchError
    val searchLoading: Boolean get() = globalSearch.searchLoading
    val findOpen: Boolean get() = editor.findOpen
    val findQuery: String get() = editor.findQuery
    var trash by mutableStateOf(false)
        private set
    var busy by mutableStateOf(false)
        private set
    private val deviceRecords = MemoDeviceRecords(gateway, viewModelScope, ::currentProfileId) { actionNotice = it }
    val devices: List<JSONObject> get() = deviceRecords.devices
    val devicesLoading: Boolean get() = deviceRecords.devicesLoading
    val devicesRefreshing: Boolean get() = deviceRecords.devicesRefreshing
    val devicesError: Boolean get() = deviceRecords.devicesError
    val devicesStale: Boolean get() = deviceRecords.devicesStale
    val revoking: Boolean get() = deviceRecords.revoking
    val revokeError: Boolean get() = deviceRecords.revokeError
    val forgetError: Int? get() = deviceRecords.forgetError
    private val noteSelection = MemoNoteSelection(gateway)
    val selecting: Boolean get() = noteSelection.selecting
    val selection: Set<String> get() = noteSelection.ids

    /**
     * deleted = 撤销时提交的删除方向：移入回收站后撤销为恢复(false)，
     * 批量恢复后撤销为重新移回(true)。
     */
    data class TrashUndo(
        val profile: String,
        val notes: List<JSONObject>,
        val serial: Long,
        val failed: Int = 0,
        val deleted: Boolean = false
    )
    val trashUndo: TrashUndo? get() = noteSelection.undo
    var actionNotice by mutableStateOf<UiText?>(null)
        private set
    fun dismissActionNotice(notice: UiText) { if (actionNotice == notice) actionNotice = null }
    private val markdownImport = MarkdownImportSession(gateway)

    /** 目录跳转目标；serial 区分重复点击，noteId 判断跨笔记过期。 */
    data class OutlineTarget(val offset: Int, val serial: Long, val noteId: String)
    val headings: List<OutlineHeading> get() = editor.headings
    val outlineTarget: OutlineTarget? get() = editor.outlineTarget
    fun refreshOutline() = editor.refreshOutline()
    fun requestOutlineJump(line: Int) = editor.requestOutlineJump(line)
    fun consumeOutlineTarget() = editor.consumeOutlineTarget()

    fun cancelSelection() = noteSelection.cancel()

    fun toggleSelection(id: String) {
        if (busy || state.optJSONObject("profile")?.optBoolean("read_only") == true) return
        noteSelection.toggle(id)
    }

    fun selectAll() {
        if (!busy) noteSelection.selectAll(notes)
    }

    fun toggleAllSelection() {
        if (!busy) noteSelection.toggleAll(notes)
    }

    fun dismissTrashUndo() {
        noteSelection.takeUndo()
    }

    /** Every result carries the committed generation, used unchanged by undo. */
    fun trashNotes(targets: List<JSONObject>, mergeUndo: Boolean = false) = action {
        val profile = currentProfileId()
        if (composingText) {
            reportText(R.string.finish_composition)
            return@action
        }
        if (!flush()) return@action
        val results = noteSelection.setDeleted(profile, targets, selected, deleted = true)
        val saved = results.filter { it.optBoolean("ok") }.map { it.getJSONObject("note") }
        if (currentProfileId() != profile) return@action
        noteSelection.keepFailures(results)
        if (saved.any { it.getString("id") == selected?.optString("id") }) {
            editor.closeNote()
        }
        noteSelection.recordUndo(profile, saved, results.size - saved.size, deleted = false, merge = mergeUndo)
        if (saved.isEmpty() && results.isNotEmpty()) {
            actionNotice = UiText(R.string.batch_result, listOf(0, results.size))
        }
        loadNotes()
    }

    fun undoTrash() {
        val group = noteSelection.takeUndo() ?: return
        viewModelScope.launch {
            while (busy || updateLocked) delay(50)
            if (group.profile == currentProfileId()) restoreTrashGroup(group)
        }
    }

    /** 回收站批量恢复；撤销 = 重新移回回收站（deleted:true），仅撤销成功项并使用成功后代次。 */
    fun restoreTrashNotes(targets: List<JSONObject>) = action {
        val profile = currentProfileId()
        if (composingText) {
            reportText(R.string.finish_composition)
            return@action
        }
        if (!flush()) return@action
        val results = noteSelection.setDeleted(profile, targets, selected, deleted = false)
        val saved = results.filter { it.optBoolean("ok") }.map { it.getJSONObject("note") }
        if (currentProfileId() != profile) return@action
        noteSelection.keepFailures(results)
        if (saved.any { it.getString("id") == selected?.optString("id") }) {
            editor.closeNote()
        }
        noteSelection.recordUndo(profile, saved, results.size - saved.size, deleted = true)
        loadNotes()
    }

    /** 回收站批量彻底删除；快照在打开确认框时冻结，确认后逐项提交，不可撤销。 */
    fun purgeNotes(targets: List<JSONObject>) = action {
        val profile = currentProfileId()
        if (composingText) {
            reportText(R.string.finish_composition)
            return@action
        }
        if (!flush()) return@action
        val results = noteSelection.purge(profile, targets, selected)
        if (currentProfileId() != profile) return@action
        val purged = results.count { it.optBoolean("ok") && it.optString("purge_state") == "purged" }
        val pending = results.count { it.optBoolean("ok") && it.optString("purge_state") == "pending" }
        val failed = results.count { !it.optBoolean("ok") }
        val currentId = selected?.optString("id")
        if (currentId != null && results.any { it.optString("id") == currentId && it.optBoolean("ok") }) {
            editor.closeNote()
        }
        // Keep failed items selected so the user can review and retry.
        noteSelection.keepFailures(results)
        val account = state.optJSONObject("profile")?.optString("kind") == "account"
        actionNotice = when {
            failed > 0 && account -> UiText(R.string.purged_pending_failed, listOf(purged, pending, failed))
            failed > 0 -> UiText(R.string.purged_count_failed, listOf(purged, failed))
            account -> UiText(R.string.purged_pending, listOf(purged, pending))
            else -> UiText(R.string.purged_count, listOf(purged))
        }
        loadNotes()
    }

    private fun restoreTrashGroup(group: TrashUndo) = action {
        if (group.profile != currentProfileId()) return@action
        val results = noteSelection.setDeleted(group.profile, group.notes, selected = null, deleted = group.deleted)
        val restored = results.count { it.optBoolean("ok") }
        actionNotice = if (restored == results.size) {
            UiText(R.string.restored_count, listOf(restored))
        } else {
            UiText(R.string.undo_result, listOf(restored, results.size - restored))
        }
        loadNotes()
    }

    /** Picker ownership and unknown receipts survive rotation in the ViewModel session. */
    fun beginMarkdownImport(): String? {
        if (busy || updateLocked || state.optJSONObject("profile")?.optBoolean("read_only") == true) return null
        markdownImport.pending?.takeIf { it.bytes != null }?.let {
            completeMarkdownImport(it.id, null, null)
            return null
        }
        return markdownImport.begin(currentProfileId())
    }
    fun cancelMarkdownImport(token: String? = null) = markdownImport.cancel(token)
    fun completeMarkdownImport(token: String, filename: String?, bytes: ByteArray?) {
        val ready = try {
            markdownImport.accept(token, currentProfileId(), filename, bytes)
        } catch (error: CoreFailure) {
            report(error)
            null
        } ?: return
        action {
            if (composingText) {
                reportText(R.string.finish_composition)
                return@action
            }
            if (!flush()) return@action
            val note = markdownImport.commit(ready)
            if (currentProfileId() != ready.profile) return@action
            editor.acceptImportedNote(note, ready.profile)
            trash = false
            query = ""
            cancelSelection()
            actionNotice = UiText(R.string.markdown_imported)
            refreshOutline()
            loadNotes()
        }
    }

    /** Installation consent temporarily locks editing without dropping its durable buffer. */
    val updateLocked: Boolean get() = (getApplication<Application>() as? MemoApplication)?.updates?.coreLocked == true

    internal val imageGateway: CoreGateway? get() = gateway as? CoreGateway
    internal val inbox = ShareInbox(application, viewModelScope)

    internal fun commitIncoming(
        item: IncomingShare,
        target: IncomingTarget,
        selection: ImageSelectionSource,
        done: () -> Unit,
    ) = action {
        if (editor.hasImageEdit || inbox.ready !== item || inbox.submitting) return@action
        val note = inbox.commit(this, gateway, item, target, selection) ?: return@action
        if (currentProfileId() != target.profile || document != target.document) return@action
        editor.acceptImportedNote(note, target.profile, target)
        trash = false
        query = ""
        cancelSelection()
        refreshOutline()
        done()
        loadNotes()
    }

    internal val canInsertImage: Boolean get() = editor.canInsertImage
    internal val imageEdit: ImageEdit? get() = editor.imageEdit
    internal fun takeInsertion(): ImageInsertion? = editor.takeInsertion()
    internal val cameraWaitMessage: Int? get() = photoWaitMessage(busy, updateLocked)

    internal fun beginImage(selection: ImageSelection?, pasted: Uri? = null, launch: (String) -> Unit = {}) = action {
        editor.beginImage(selection, pasted, launch)
    }

    internal fun finishImage(token: String, image: ImageSource?) {
        val operation = editor.takeImageEdit(token, image, cameraWaitMessage) ?: return
        if (image != null) action { editor.applyImage(operation, image) }
    }

    internal val imageExportConfirmation: ImageExportConfirmation? get() = noteExport.imageConfirmation

    internal fun requestNoteExport() {
        if (busy || updateLocked || noteExport.active) return
        if (!editorOpen || content.isBlank() || selected?.optString("purge_state") in setOf("pending", "purged")) return
        if (composingText) {
            reportText(R.string.finish_composition)
            return
        }
        val native = imageGateway
        if (native == null || !content.contains("![")) {
            beginNoteExport()
            return
        }
        val source = content
        val saved = selected
        val captured = editor.revision
        val profileId = currentProfileId()
        action {
            val anchor = gateway.obj("attachment_editor_anchor", "profile_id" to profileId)
            val sameEditor = editor.currentEditor && editor.revision == captured
            if (!sameEditor || composingText || profileId != currentProfileId()) return@action
            val request = anchor.put("profile_id", profileId).put("content", source)
                .put("id", saved?.optString("id") ?: JSONObject.NULL)
                .put("expected_generation", saved?.optString("generation") ?: JSONObject.NULL).put("text_only", false)
            noteExport.prepareNative(native, request)
        }
    }

    internal fun finishImageExportConfirmation(textOnly: Boolean) {
        val confirmation = noteExport.takeImageConfirmation() ?: return
        if (!textOnly) return
        action {
            val native = imageGateway ?: return@action
            noteExport.prepareTextOnly(native, confirmation)
        }
    }

    internal suspend fun flushForScheduledBackup(): Boolean =
        !busy && !noteExport.active && !editor.hasImageEdit && !composingText && flush()

    /** Refuses handoff while composition or another UI operation is unresolved. */
    suspend fun prepareUpdate(): Boolean {
        if (busy || noteExport.active || editor.hasImageEdit) return false
        if (composingText || !flush()) return false
        val native = gateway as? CoreGateway ?: return false
        native.pauseForUpdate()
        return true
    }
    fun composing(active: Boolean) {
        editor.composing(active)
        if (!active) lastEvent = ""
    }
    private var lastEvent = ""
    private var listRequest = 0L
    private var stateRequest = 0L
    internal val deviceSession: Long get() = deviceRecords.deviceSession
    internal val noteExport = NoteExportCoordinator(
        getApplication<Application>(),
        viewModelScope,
        { actionNotice = UiText(R.string.note_export_success) },
        ::reportText
    )
    internal val composingText: Boolean get() = editor.composingText
    fun takeExportData(): JSONObject? = noteExport.takeExportData()
    internal fun currentProfileId() = state.optJSONObject("profile")?.optString("id") ?: "local"

    internal val listRefresh = ListRefresh(this, gateway, ::refresh) { actionNotice = UiText(it) }

    init {
        viewModelScope.launch {
            while (true) {
                if (!updateLocked && !busy) runCatching { refresh() }.onFailure { report(it) }
                delay(1000)
            }
        }
    }

    val saveFailed: Boolean get() = localStatus.resource == R.string.save_failed

    fun reportText(resource: Int) { message = UiText(resource) }

    fun dismissMessage() { message = null }

    fun edit(text: String) {
        if (!updateLocked) editor.edit(text)
    }

    suspend fun flush(): Boolean = editor.flush()

    private fun acceptState(next: JSONObject) {
        // Opening a cross-space search hit can replace the profile without going through refresh().
        if (currentProfileId() != next.optJSONObject("profile")?.optString("id")) {
            listRefresh.invalidate()
            actionNotice = null
        }
        state = next
        // Revoke before recomposition or a pending clipboard callback can run,
        // including a 401 which can change the session without switching profiles.
        ImageClip.bind(
            next.optJSONObject("profile")?.optString("id"),
            shareBinding(),
            next.optJSONObject("attachments")?.optString("selection_revision")
        )
        NoteCopies.invalidate(getApplication<Application>())
    }

    private suspend fun refresh() {
        val request = ++stateRequest
        val next = gateway.obj("state")
        if (request != stateRequest) return
        val previousProfileId = currentProfileId()
        val nextProfileId = next.optJSONObject("profile")?.optString("id")
        acceptState(next)
        if (previousProfileId != nextProfileId) {
            cancelSelection()
            dismissTrashUndo()
            markdownImport.cancel()
            globalSearch.invalidate()
            deviceRecords.invalidate()
            val pendingQuery = searchQuery
            if (pendingQuery.isNotBlank()) searchNotes(pendingQuery)
        }
        editor.followRedirects(next.optJSONObject("redirects")) { request == stateRequest }
        val event = next.optString("event_seq")
        if (event != lastEvent) {
            lastEvent = event
            loadNotes()
            val selectedRequest = stateRequest
            editor.refreshSelected { selectedRequest == stateRequest }
        }
    }

    internal val bootstrap: JSONObject?
        get() = state.optJSONObject("sync")?.optJSONObject("bootstrap")

    private suspend fun loadNotes() {
        val request = ++listRequest
        if (bootstrap != null) {
            notes = emptyList()
            return
        }
        val found = gateway.array(
            "list",
            "profile_id" to currentProfileId(),
            "query" to query,
            "deleted" to trash
        ).objects()
        if (request == listRequest) {
            notes = found
            noteSelection.keepVisible(found)
        }
    }

    fun search(value: String) {
        if (busy) return
        cancelSelection()
        query = value
        viewModelScope.launch { runCatching { loadNotes() }.onFailure { report(it) } }
    }

    fun searchNotes(value: String) = globalSearch.search(value)
    fun retrySearch() = globalSearch.retry()

    /** 打开全局搜索命中：必要时先切空间，取全文后进入编辑器并注入查询供查找条定位首个命中。 */
    fun openSearchHit(hit: JSONObject) = action { openSearchResult(hit, searchQuery) }

    private suspend fun openSearchResult(hit: JSONObject, term: String, confirmed: Boolean = false) {
        if (!flush()) return
        val profileId = hit.optString("profile_id")
        if (profileId.isNotEmpty() && profileId != currentProfileId()) {
            if (!confirmed && !confirmLeaveImages { openSearchResult(hit, term, true) }) return
            gateway.call("switch", "profile_id" to profileId)
            acceptState(gateway.obj("state"))
        }
        editor.openNote(hit.getString("note_id"), profileId.ifEmpty(::currentProfileId), term)
        loadNotes()
    }

    fun openFind() = editor.openFind()
    fun closeFind() = editor.closeFind()
    fun updateFindQuery(value: String) = editor.updateFindQuery(value)

    fun showTrash(value: Boolean) = action {
        if (!flush()) return@action
        cancelSelection()
        trash = value
        editor.closeNote()
        query = ""
        closeFind()
        loadNotes()
    }

    fun newNote() = action {
        if (bootstrap == null && flush()) editor.newDraft()
    }

    fun open(note: JSONObject) = action {
        if (flush()) editor.openNote(note.getString("id"), currentProfileId())
    }

    fun backToList() = action {
        if (flush()) editor.closeEditor()
    }
    fun retrySave() = action { flush() }

    fun copyAsNewNote() = action { editor.copyAsNewNote() }

    fun setDeleted(deleted: Boolean) {
        if (deleted) {
            selected?.let { trashNotes(listOf(it)) }
            return
        }
        restoreSelected()
    }
    private fun restoreSelected() = action { editor.restoreSelected() }

    /** Confirmation captures the original note/version; a later selection cannot retarget deletion. */
    fun purge(target: JSONObject) = action {
        if (!flush()) return@action
        val result = gateway.obj(
            "purge",
            "profile_id" to target.getString("profile_id"),
            "id" to target.getString("id"),
            "expected_generation" to target.getString("generation")
        )
        editor.closeNote()
        message = UiText(if (result.optString("purge_state") == "purged") R.string.purge_done else R.string.purge_pending)
        loadNotes()
    }

    fun toggleTask(line: Int) = action { editor.toggleTask(line) }

    fun sync() = action {
        if (!flush()) return@action
        if (bootstrap == null) {
            if (!listRefresh.running) gateway.call("sync")
        } else {
            gateway.call("resume_bootstrap", "profile_id" to currentProfileId())
            refresh()
        }
    }

    internal fun cancelBootstrap() = action {
        if (bootstrap == null) return@action
        val result = gateway.obj("cancel_bootstrap", "profile_id" to currentProfileId())
        if (result.optBoolean("canceled")) {
            gateway.call("switch", "profile_id" to "local")
            clearSelection()
        }
        refreshAll()
    }

    internal data class LeaveImages(val source: String, val count: Int, val continueLeaving: suspend () -> Unit)

    internal var leaveImages by mutableStateOf<LeaveImages?>(null)
        private set

    private suspend fun confirmLeaveImages(proceed: suspend () -> Unit): Boolean {
        val source = currentProfileId()
        if (state.optJSONObject("profile")?.optString("kind") != "account") return true
        val current = gateway.obj("state")
        if (current.optJSONObject("profile")?.optString("id") != source || currentProfileId() != source) return false
        val count = current.optJSONObject("attachments")?.optInt("local_only") ?: 0
        if (count == 0) return true
        leaveImages = LeaveImages(source, count, proceed)
        return false
    }

    private suspend fun leaveSpace(target: String?, confirmed: Boolean, source: String = currentProfileId()) {
        if (!flush() || source != currentProfileId() || target == source) return
        if (!confirmed && !confirmLeaveImages { leaveSpace(target, true, source) }) return
        if (target == null) {
            accounts.logout(source)
        } else {
            gateway.call("switch", "profile_id" to target)
            clearSelection()
            refreshAll()
        }
    }

    internal suspend fun activateDataset(activate: suspend () -> Unit): Boolean {
        if (busy || updateLocked || composingText) return false
        busy = true
        stateRequest++
        listRequest++
        try {
            if (!flush()) return false
            activate()
            clearSelection()
            notes = emptyList()
            refreshAll()
            return true
        } finally {
            busy = false
        }
    }

    fun switchProfile(profile: String) = action { leaveSpace(profile, false) }

    internal fun finishLeaveImages(continueLeaving: Boolean): String? {
        val context = leaveImages ?: return null
        leaveImages = null
        if (currentProfileId() != context.source) return null
        if (continueLeaving) action { context.continueLeaving() }
        return context.source
    }

    private val accounts =
        AccountActions(
            gateway,
            ::flush,
            ::refreshAll,
            ::clearSelection,
            { message = it },
            { state },
            ::currentProfileId
        )

    /** Completes only after the auth receipt and refreshed target agree; failures keep the form. */
    fun authenticate(
        register: Boolean,
        server: String,
        username: String,
        password: String,
        invite: String,
        device: String,
        onSuccess: () -> Unit = {}
    ) = action {
        accounts.authenticate(register, server, username, password, invite, device, onSuccess)
    }

    internal var imageCopyConfirmation by mutableStateOf<ImageCopyConfirmation?>(null)
        private set
    fun importLocal(sourceProfileId: String = "local") = action {
        imageCopyConfirmation = accounts.importLocal(sourceProfileId)
    }

    internal fun finishImageCopy(continueWithText: Boolean) {
        val pending = imageCopyConfirmation ?: return
        imageCopyConfirmation = null
        if (continueWithText) action { accounts.importLocal(pending.source, pending) }
    }

    internal fun retryAttachmentDownloads() = action {
        gateway.call("attachment_retry_downloads", "profile_id" to currentProfileId())
        refreshAll()
    }

    fun logout() = action { leaveSpace(null, false) }

    fun loadDevices() = deviceRecords.loadDevices()
    fun forgetDevice(id: String) = deviceRecords.forgetDevice(id)
    fun revokeDevice(id: String) = deviceRecords.revokeDevice(id)

    suspend fun export(allFrom: String? = null): JSONObject? {
        if (busy || updateLocked || noteExport.active) return null
        busy = true
        return try {
            prepareExport(allFrom)
        } catch (error: kotlinx.coroutines.CancellationException) {
            throw error
        } catch (error: Exception) {
            report(error)
            null
        } finally {
            busy = false
        }
    }

    fun foreground(active: Boolean) {
        if (updateLocked) return
        viewModelScope.launch {
            if (!active) flush()
            runCatching { gateway.call("foreground", "active" to active) }.onFailure { report(it) }
        }
    }

    private fun clearSelection() {
        listRefresh.invalidate()
        cancelSelection()
        dismissTrashUndo()
        actionNotice = null
        markdownImport.cancel()
        editor.reset()
        notes = emptyList()
        deviceRecords.invalidate()
        listRequest++
        globalSearch.clear()
        query = ""
        trash = false
    }

    private suspend fun refreshAll() {
        lastEvent = ""
        refresh()
        loadNotes()
    }

    private fun action(block: suspend () -> Unit) {
        if (busy || updateLocked) return
        busy = true
        stateRequest++
        listRequest++
        viewModelScope.launch {
            try { block() } catch (error: kotlinx.coroutines.CancellationException) {
                throw error
            } catch (error: Exception) {
                report(error)
            } finally { busy = false }
        }
    }

    fun report(error: Throwable) {
        message = UiText(errorResource((error as? CoreFailure)?.code))
    }
}

/** Keep recoverable errors in their UI owner while propagating cancellation and fatal failures. */
internal inline fun <T> runMemoOperation(operation: () -> T): Result<T> = runCatching(operation).onFailure { error ->
    if (error is CancellationException || error !is Exception) throw error
}

internal suspend fun MemoModel.imageUsage(profileId: String, local: Boolean): JSONObject =
    gateway.call(if (local) "local_image_usage" else "attachment_usage", "profile_id" to profileId) as JSONObject

internal suspend fun MemoModel.highlightCode(source: String): CodeHighlights {
    val result = gateway.obj("highlight_code", "source" to source)
    return withContext(Dispatchers.Default) { CodeHighlights(result) }
}

internal fun MemoModel.shareNoteTarget(binding: ShareBinding): ShareTarget? {
    val id = selected?.optString("id") ?: return null
    if (composingText || binding != shareBinding()) return null
    val note = selected?.takeIf { it.optString("id") == id && !it.optBoolean("deleted") } ?: return null
    return ShareTarget(binding, id, note.getString("generation"), note.optString("title"))
}

internal suspend fun MemoModel.incomingNotes(profile: String, term: String): List<JSONObject> =
    gateway.array("list", "profile_id" to profile, "query" to term, "deleted" to false).objects()

internal suspend fun MemoModel.incomingNote(profile: String, id: String): JSONObject =
    gateway.obj("get", "profile_id" to profile, "id" to id)

private suspend fun MemoModel.prepareExport(allFrom: String?): JSONObject? {
    if (!flush()) return null
    val profileId = currentProfileId()
    if (allFrom != null && profileId != allFrom) return null
    val includeDeleted = trash || allFrom != null
    val deletedOnly = trash && allFrom == null
    val native = imageGateway
    if (native == null) {
        return gateway.obj(
            "export",
            "profile_id" to profileId,
            "include_deleted" to includeDeleted,
            "deleted_only" to deletedOnly
        ).also(noteExport::rememberExportData)
    } else {
        val request = gateway.obj("attachment_editor_anchor", "profile_id" to profileId)
            .put("profile_id", profileId).put("note_set", true).put("include_deleted", includeDeleted)
            .put("deleted_only", deletedOnly).put("text_only", false)
        noteExport.prepareNative(native, request)
        return null
    }
}
