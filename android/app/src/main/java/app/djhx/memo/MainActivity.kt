package app.djhx.memo

import android.content.ActivityNotFoundException
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.provider.DocumentsContract
import android.util.Base64
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.activity.viewModels
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject

/** 原生主界面；退出到后台前请求本地提交，云端失败不阻止离线编辑。 */
class MainActivity : ComponentActivity() {
    private val updateInstallers = UpdateResultLaunchers(activityResultRegistry) { attempt ->
        (application as MemoApplication).updates.systemInstallerReturned(attempt)
    }
    internal fun launchUpdateInstaller(staged: StagedUpdate) {
        if (isFinishing || isDestroyed || !lifecycle.currentState.isAtLeast(androidx.lifecycle.Lifecycle.State.STARTED)) {
            updateFailure("UPDATE_INSTALL_BACKGROUND")
        }
        updateInstallers.launch(staged)
    }
    private val model: MemoModel by viewModels()
    internal val presentation by lazy { PresentationStore(applicationContext) }
    private val backupSchedule = BackupScheduleSettings(this) { model.reportText(it) }
    private val storageInventory = StorageInventory(this)
    private val preferenceFiles = PreferenceFiles(this) { model.reportText(it) }
    private val backupFiles = BackupFiles(
        this,
        { model.flush() },
        { id, revision ->
            model.activateDataset {
                (application as MemoApplication).gateway.activateDataset(
                    id,
                    revision
                )
            }
        },
        { model.reportText(it) },
    )
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        if (savedInstanceState == null) receiveShare(intent)
        updateInstallers.restore((application as MemoApplication).updates.systemInstallerCallbacks)
        setContent {
            MemoPresentation(presentation) {
                ThemeSystemBars(window)
                CompositionLocalProvider(
                    LocalPreferenceFiles provides preferenceFiles,
                    LocalBackupFiles provides backupFiles,
                    LocalBackupSchedule provides backupSchedule,
                    LocalStorageInspection provides ::showStorageInspection,
                    LocalStorageInventory provides storageInventory::show,
                ) {
                    MemoScreen(model, ::openLink, rememberInternetRouteAvailable())
                }
            }
        }
    }
    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        receiveShare(intent)
    }

    private fun receiveShare(source: Intent) {
        if (source.action != Intent.ACTION_SEND && source.action != Intent.ACTION_SEND_MULTIPLE) return
        setIntent(Intent(Intent.ACTION_MAIN))
        if (source.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY == 0) model.inbox.receive(source)
    }

    override fun onStart() {
        super.onStart()
        (application as MemoApplication).backupScheduler.connectEditor(this, model::flushForScheduledBackup)
        model.foreground(true)
        (application as MemoApplication).updates.foreground(this, true)
    }
    override fun onStop() {
        (application as MemoApplication).updates.foreground(this, false)
        model.foreground(false)
        super.onStop()
    }
    override fun onDestroy() {
        (application as MemoApplication).backupScheduler.disconnectEditor(this)
        updateInstallers.clear()
        super.onDestroy()
    }
    private fun openLink(url: String) {
        if (!MarkdownSafety.safeLink(url)) return
        try {
            startActivity(
                Intent(Intent.ACTION_VIEW, Uri.parse(url)).addCategory(Intent.CATEGORY_BROWSABLE)
            )
        } catch (_: ActivityNotFoundException) { model.reportText(R.string.error_browser) }
    }
}

@Composable
@Suppress("CyclomaticComplexMethod", "TooGenericExceptionCaught")
internal fun MemoScreen(model: MemoModel, onLink: (String) -> Unit, deviceHasInternetRoute: Boolean = true) {
    var settings by rememberSaveable { mutableStateOf(false) }
    var settingsTab by rememberSaveable { mutableStateOf("display") }
    var more by remember { mutableStateOf(false) }
    var statusDetails by remember { mutableStateOf(false) }
    var preview by rememberSaveable { mutableStateOf(false) }
    var purgeTarget by remember { mutableStateOf<org.json.JSONObject?>(null) }
    var purgeBatchTarget by remember { mutableStateOf<List<org.json.JSONObject>?>(null) }
    var outlineSheet by rememberSaveable { mutableStateOf(false) }
    val snackbar = remember { SnackbarHostState() }
    val accessibility = androidx.compose.ui.platform.LocalAccessibilityManager.current
    val undoGroup = model.trashUndo
    val undoRestoring = undoGroup?.deleted == true
    val undoLabel = stringResource(if (undoRestoring) R.string.undo else R.string.undo_trash)
    val undoText = when {
        (undoGroup?.failed ?: 0) > 0 && undoRestoring ->
            stringResource(R.string.undo_result, undoGroup?.notes?.size ?: 0, undoGroup?.failed ?: 0)
        (undoGroup?.failed ?: 0) > 0 ->
            stringResource(R.string.batch_result, undoGroup?.notes?.size ?: 0, undoGroup?.failed ?: 0)
        undoRestoring ->
            stringResource(R.string.restored_count, undoGroup?.notes?.size ?: 0)
        else ->
            stringResource(R.string.trashed_count, undoGroup?.notes?.size ?: 0)
    }
    val actionNotice = model.actionNotice
    val noticeContext = LocalContext.current
    LaunchedEffect(actionNotice) {
        val notice = actionNotice ?: return@LaunchedEffect
        snackbar.showSnackbar(notice.resolve(noticeContext))
        model.dismissActionNotice(notice)
    }
    LaunchedEffect(undoGroup?.serial) {
        val group = undoGroup ?: return@LaunchedEffect
        snackbar.currentSnackbarData?.dismiss()
        val timeout = accessibility?.calculateRecommendedTimeoutMillis(
            8000L, containsIcons = true, containsText = true, containsControls = true
        ) ?: 8000L
        val timer = launch {
            kotlinx.coroutines.delay(timeout)
            snackbar.currentSnackbarData?.dismiss()
        }
        val result = snackbar.showSnackbar(
            undoText,
            undoLabel,
            withDismissAction = true,
            duration = SnackbarDuration.Indefinite
        )
        timer.cancel()
        if (result == SnackbarResult.ActionPerformed) {
            model.undoTrash()
        } else if (model.trashUndo?.serial == group.serial) model.dismissTrashUndo()
    }
    val clipboard = LocalClipboardManager.current
    val scope = rememberCoroutineScope()
    val shareBinding = model.shareBinding()
    var shareTarget by remember(shareBinding) { mutableStateOf<ShareTarget?>(null) }
    var showingCopy by remember(model.document) { mutableStateOf(false) }
    if (showingCopy && model.editorOpen && model.selected?.optBoolean("deleted") != true) {
        val linkAction: (() -> Unit)? = if (shareBinding != null && model.selected != null && deviceHasInternetRoute) {
            {
                showingCopy = false
                scope.launch { shareTarget = model.shareNoteTarget(shareBinding) }
                Unit
            }
        } else {
            null
        }
        CopyChooser(model, linkAction) { showingCopy = false }
    }
    shareTarget?.let { target -> ShareDialog(model, target) { shareTarget = null } }
    val context = LocalContext.current
    val menuConfiguration = LocalConfiguration.current
    val currentContext = rememberUpdatedState(context)
    var savedExportId by rememberSaveable { mutableStateOf<String?>(null) }
    val noteExportId = model.noteExport.session.id ?: savedExportId
    noteExportId?.let { id ->
        LaunchedEffect(id) { savedExportId = id }
        key(id) {
            NoteExportPicker(id, model) { completed -> if (savedExportId == completed) savedExportId = null }
        }
    }
    val exporter = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/zip")) { uri ->
        val payload = model.takeExportData()
        if (uri != null && payload != null) {
            scope.launch {
                runCatching {
                    withContext(Dispatchers.IO) {
                        val bytes = Base64.decode(payload.getString("bytes_base64"), Base64.DEFAULT)
                        try {
                            checkNotNull(context.contentResolver.openOutputStream(uri, "wt")).use { stream ->
                                stream.write(bytes)
                                stream.flush()
                            }
                        } catch (error: Exception) {
                            runCatching { DocumentsContract.deleteDocument(context.contentResolver, uri) }
                            throw error
                        }
                    }
                }.onSuccess {
                    android.widget.Toast.makeText(
                        context,
                        currentContext.value.getString(R.string.export_success),
                        android.widget.Toast.LENGTH_LONG
                    ).show()
                }
                    .onFailure { error ->
                        val resource = when (error) {
                            is SecurityException -> R.string.export_permission
                            is java.io.FileNotFoundException -> R.string.export_missing
                            is java.io.IOException -> R.string.export_io
                            else -> R.string.export_incomplete
                        }
                        model.reportText(resource)
                    }
            }
        }
    }
    var importTarget by rememberSaveable { mutableStateOf<String?>(null) }
    var pickerToken by rememberSaveable { mutableStateOf<String?>(null) }
    val importer = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        val token = pickerToken
        pickerToken = null
        if (token == null) return@rememberLauncherForActivityResult
        if (uri == null) {
            model.cancelMarkdownImport(token)
        } else {
            scope.launch {
                try {
                    val file = readMarkdownFile(context, uri)
                    model.completeMarkdownImport(token, file.first, file.second)
                } catch (error: kotlinx.coroutines.CancellationException) { throw error } catch (error: CoreFailure) {
                    model.cancelMarkdownImport(token)
                    model.report(error)
                } catch (_: Exception) {
                    model.cancelMarkdownImport(token)
                    model.reportText(R.string.import_read_failed)
                }
            }
        }
    }
    val launchImport: () -> Unit = {
        if (pickerToken == null) {
            model.beginMarkdownImport()?.let { token ->
                pickerToken = token
                importer.launch(arrayOf("text/markdown", "text/plain", "application/octet-stream"))
            }
        }
    }
    val imageSelectionSource = remember(model) { ImageSelectionSource(model::takeInsertion) }
    BackHandler(model.selecting && !settings) { if (!model.busy) model.cancelSelection() }
    BackHandler(model.editorOpen && !settings) { model.backToList() }
    val profile = model.state.optJSONObject("profile")
    val bootstrap = model.bootstrap
    val readOnly = profile?.optBoolean("read_only") == true || model.selected?.optBoolean("deleted") == true
    val showInsertImage = model.canInsertImage && !readOnly && !preview
    val imageEnabled = !model.busy && model.imageEdit == null && !model.updateLocked
    val insertImage = {
        more = false
        model.beginImage(imageSelectionSource.selection(model.content))
    }
    model.imageEdit?.let { edit ->
        key(edit.token) {
            if (showInsertImage && (!model.updateLocked || edit.shot != null)) {
                ImageInputPanel(model, edit)
            } else {
                LaunchedEffect(edit) { model.completeImage(edit.token, null) }
            }
        }
    }
    val focusManager = LocalFocusManager.current
    val openSettings: (String) -> Unit = { tab ->
        focusManager.clearFocus(force = true)
        settingsTab = tab
        settings = true
    }
    val export: () -> Unit = { scope.launch { model.export()?.let { exporter.launch(it.getString("filename")) } } }
    val statusLabel = stringResource(R.string.status_details)
    val editorStatus = if (model.editorOpen) {
        listOf(
            shortProfileLabel(profile),
            model.localStatus.resolve(LocalContext.current),
            cloudLabel(model.state.optJSONObject("sync"))
        )
            .joinToString(", ")
    } else {
        null
    }
    Scaffold(
        modifier = Modifier.coveredBySettings(settings).background(MaterialTheme.colorScheme.background)
            .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal)),
        snackbarHost = {
            SnackbarHost(snackbar, modifier = Modifier.padding(horizontal = 12.dp, vertical = 8.dp)) { data ->
                Snackbar(
                    snackbarData = data,
                    shape = RoundedCornerShape(16.dp),
                    containerColor = MaterialTheme.colorScheme.inverseSurface,
                    contentColor = MaterialTheme.colorScheme.inverseOnSurface,
                    actionColor = MaterialTheme.colorScheme.inversePrimary
                )
            }
        },
        containerColor = MaterialTheme.colorScheme.background,
        contentWindowInsets = WindowInsets(0, 0, 0, 0),
        topBar = {
            Column(Modifier.windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Top)).fillMaxWidth()) {
                Row(
                    Modifier.fillMaxWidth().padding(horizontal = 8.dp).background(
                        if (model.selecting) MaterialTheme.colorScheme.primaryContainer else MaterialTheme.colorScheme.background,
                        RoundedCornerShape(16.dp)
                    ).heightIn(min = 64.dp),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    if (model.selecting && !model.editorOpen) {
                        MemoIconButton(
                            R.drawable.ic_ui_x,
                            stringResource(R.string.cancel),
                            !model.busy
                        ) { model.cancelSelection() }
                        Text(
                            stringResource(R.string.selected_count, model.selection.size),
                            Modifier.weight(1f),
                            style = MaterialTheme.typography.titleMedium,
                            color = MaterialTheme.colorScheme.primary
                        )
                        val allLabel = stringResource(R.string.select_all_results)
                        val selectedState = when {
                            model.selection.isEmpty() -> androidx.compose.ui.state.ToggleableState.Off
                            model.selection.size == model.notes.size -> androidx.compose.ui.state.ToggleableState.On
                            else -> androidx.compose.ui.state.ToggleableState.Indeterminate
                        }
                        TriStateCheckbox(
                            state = selectedState,
                            onClick = model::toggleAllSelection,
                            enabled = !model.busy && model.notes.isNotEmpty(),
                            modifier = Modifier.semantics { contentDescription = allLabel }
                        )
                        if (model.trash) {
                            MemoIconButton(
                                R.drawable.ic_ui_rotate_ccw,
                                stringResource(R.string.restore),
                                !model.busy && model.selection.isNotEmpty()
                            ) {
                                model.restoreTrashNotes(model.notes.filter { it.getString("id") in model.selection })
                            }
                            CompositionLocalProvider(LocalContentColor provides MaterialTheme.colorScheme.error) {
                                MemoIconButton(
                                    R.drawable.ic_ui_trash_2,
                                    stringResource(R.string.purge_note),
                                    !model.busy && model.selection.isNotEmpty(),
                                    danger = true
                                ) {
                                    purgeBatchTarget = model.notes.filter { it.getString("id") in model.selection }
                                        .map { org.json.JSONObject(it.toString()) }
                                }
                            }
                        } else {
                            CompositionLocalProvider(LocalContentColor provides MaterialTheme.colorScheme.error) {
                                MemoIconButton(
                                    R.drawable.ic_ui_trash_2,
                                    stringResource(R.string.move_trash),
                                    !model.busy && model.selection.isNotEmpty(),
                                    danger = true
                                ) {
                                    model.trashNotes(model.notes.filter { it.getString("id") in model.selection })
                                }
                            }
                        }
                    }
                    if (!model.selecting || model.editorOpen) {
                        if (model.editorOpen || model.trash) {
                            MemoIconButton(R.drawable.ic_ui_arrow_left, stringResource(R.string.back), !model.busy) {
                                if (model.editorOpen) model.backToList() else model.showTrash(false)
                            }
                        } else {
                            Spacer(Modifier.width(12.dp))
                        }
                        Column(
                            Modifier.weight(1f).heightIn(min = 48.dp)
                                .semantics { editorStatus?.let { contentDescription = it } }
                                .clickable(onClickLabel = statusLabel.takeIf { model.editorOpen }) {
                                    if (model.editorOpen) statusDetails = true else openSettings("spaces")
                                }
                                .padding(vertical = 4.dp),
                            verticalArrangement = Arrangement.Center
                        ) {
                            Row(verticalAlignment = Alignment.CenterVertically) {
                                val title = when {
                                    model.editorOpen -> shortProfileLabel(profile)
                                    model.trash -> stringResource(R.string.trash)
                                    else -> stringResource(R.string.app_name)
                                }
                                val typography = MaterialTheme.typography
                                Text(
                                    title,
                                    modifier = Modifier.weight(1f, fill = false),
                                    style = if (model.editorOpen) typography.titleMedium else typography.titleLarge,
                                    fontWeight = FontWeight.Medium,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis
                                )
                                if (model.editorOpen) {
                                    Icon(painterResource(R.drawable.ic_ui_chevron_down), null, Modifier.size(18.dp))
                                }
                            }
                            val subtitle = if (model.editorOpen) editorSaveNotice(model) else shortProfileLabel(profile)
                            if (subtitle != null) {
                                Text(
                                    subtitle,
                                    style = MaterialTheme.typography.labelMedium,
                                    color = if (model.saveFailed) {
                                        MaterialTheme.colorScheme.error
                                    } else {
                                        MaterialTheme.colorScheme.onSurfaceVariant
                                    }
                                )
                            }
                        }
                        if (showInsertImage) {
                            MemoIconButton(
                                R.drawable.ic_ui_image,
                                stringResource(R.string.insert_image),
                                imageEnabled,
                                onClick = insertImage
                            )
                        }
                        if (model.editorOpen) {
                            MemoIconButton(
                                if (preview) R.drawable.ic_ui_pencil else R.drawable.ic_ui_eye,
                                stringResource(if (preview) R.string.source else R.string.preview)
                            ) {
                                model.retrySave()
                                preview = !preview
                            }
                        } else {
                            MemoIconButton(
                                cloudIcon(model.state.optJSONObject("sync"), showSynced = true),
                                statusLabel
                            ) { statusDetails = true }
                        }
                        Box {
                            MemoIconButton(
                                R.drawable.ic_ui_ellipsis,
                                stringResource(R.string.more_actions),
                                !model.busy
                            ) { more = true }
                            DropdownMenu(expanded = more, onDismissRequest = { more = false }) {
                                CompositionLocalProvider(
                                    LocalContext provides context,
                                    LocalConfiguration provides menuConfiguration
                                ) {
                                    if (model.editorOpen && !preview && !readOnly) {
                                        MemoMenuItem(
                                            R.drawable.ic_ui_search,
                                            stringResource(R.string.find_replace),
                                            !model.busy
                                        ) {
                                            more = false
                                            model.openFind()
                                        }
                                    }
                                    if (model.editorOpen && model.selected != null && !readOnly) {
                                        MemoMenuItem(
                                            R.drawable.ic_ui_table_of_contents,
                                            stringResource(R.string.outline_title),
                                            !model.busy
                                        ) {
                                            more = false
                                            outlineSheet = true
                                        }
                                    }
                                    val hasEditorTools = model.editorOpen && !readOnly
                                    if (hasEditorTools && (!preview || model.selected != null)) HorizontalDivider()
                                    if (hasEditorTools && model.content.isNotBlank()) {
                                        MemoMenuItem(
                                            R.drawable.ic_ui_globe,
                                            stringResource(R.string.share_note),
                                            !model.busy && !model.composingText
                                        ) {
                                            more = false
                                            showingCopy = true
                                        }
                                    }
                                    if (model.editorOpen && model.selected != null) {
                                        val deleted = model.selected!!.optBoolean("deleted")
                                        val purgeState = model.selected!!.optString("purge_state")
                                        if (deleted && purgeState != "purged") {
                                            MemoMenuItem(
                                                R.drawable.ic_ui_rotate_ccw,
                                                stringResource(R.string.restore),
                                                !model.busy && purgeState != "pending" &&
                                                    profile?.optBoolean("read_only") != true
                                            ) {
                                                more = false
                                                model.setDeleted(false)
                                            }
                                        }
                                    }
                                    if (!model.editorOpen) {
                                        MemoMenuItem(
                                            R.drawable.ic_ui_file_input,
                                            stringResource(R.string.import_note),
                                            !model.busy && bootstrap == null && profile != null && !profile.optBoolean("read_only")
                                        ) {
                                            more = false
                                            importTarget = profile?.optString("id")
                                        }
                                    }
                                    MemoMenuItem(
                                        R.drawable.ic_ui_file_output,
                                        stringResource(
                                            if (model.editorOpen) {
                                                R.string.export_current_note
                                            } else if (model.trash) R.string.export_trash_zip else R.string.export_note_set_zip
                                        ),
                                        enabled = !model.busy && bootstrap == null && !model.noteExport.writing && noteExportId == null &&
                                            (!model.editorOpen || model.content.isNotBlank())
                                    ) {
                                        more = false
                                        if (model.editorOpen) {
                                            model.requestNoteExport()
                                        } else {
                                            export()
                                        }
                                    }
                                    if (!model.editorOpen) {
                                        HorizontalDivider()
                                        MemoMenuItem(
                                            if (model.trash) R.drawable.ic_ui_arrow_left else R.drawable.ic_ui_recycle,
                                            stringResource(if (model.trash) R.string.back_notes else R.string.trash)
                                        ) {
                                            more = false
                                            model.showTrash(!model.trash)
                                        }
                                        MemoMenuItem(
                                            R.drawable.ic_ui_settings,
                                            stringResource(R.string.settings_short)
                                        ) {
                                            more = false
                                            openSettings("display")
                                        }
                                    }
                                    if (model.editorOpen && model.selected != null) {
                                        val deleted = model.selected!!.optBoolean("deleted")
                                        val purgeState = model.selected!!.optString("purge_state")
                                        if (!deleted || purgeState != "purged") {
                                            HorizontalDivider()
                                            Spacer(Modifier.height(8.dp))
                                            if (deleted) {
                                                MemoMenuItem(
                                                    R.drawable.ic_ui_trash_2,
                                                    stringResource(R.string.purge_note),
                                                    !model.busy && purgeState != "pending" &&
                                                        profile?.optBoolean("read_only") != true,
                                                    danger = true
                                                ) {
                                                    more = false
                                                    purgeTarget = org.json.JSONObject(model.selected.toString())
                                                        .put("profile_id", profile!!.getString("id"))
                                                }
                                            } else {
                                                MemoMenuItem(
                                                    R.drawable.ic_ui_trash_2,
                                                    stringResource(R.string.delete),
                                                    !model.busy && profile?.optBoolean("read_only") != true,
                                                    danger = true
                                                ) {
                                                    more = false
                                                    model.setDeleted(true)
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                AttentionBanner(model, onSettings = openSettings)
                UpdateNotice(model) { openSettings("updates") }
                val syncState = model.state.optJSONObject("sync")?.optString("state")
                val showOffline = when (syncState) {
                    "offline" -> true
                    "pending", "syncing", "synced" -> !deviceHasInternetRoute
                    else -> false // Keep sign-in, recovery and sync errors authoritative.
                }
                if (model.editorOpen && profile?.optString("kind") == "account" && showOffline) {
                    OfflineEditingNotice { statusDetails = true }
                }
            }
        },
        floatingActionButton = {
            val canCreate = !model.editorOpen && !model.trash && !model.selecting && bootstrap == null
            if (canCreate && profile?.optBoolean("read_only") != true) {
                NewNoteButton(enabled = !model.busy) {
                    preview = false
                    model.newNote()
                }
            }
        }
    ) { padding ->
        Column(Modifier.padding(padding).fillMaxSize().navigationBarsPadding().imePadding()) {
            if (model.busy) LinearProgressIndicator(Modifier.fillMaxWidth())
            if (model.editorOpen) {
                val codeHighlights = rememberCodeHighlights(model.content, model)
                ConflictInfo(model.selected)
                when (model.selected?.optString("purge_state")) {
                    "pending" -> Text(stringResource(R.string.purge_pending), Modifier.padding(16.dp))
                    "rejected" -> Text(stringResource(R.string.purge_rejected), Modifier.padding(16.dp))
                    "purged" -> Text(stringResource(R.string.note_purged), Modifier.padding(16.dp))
                }
                if (model.saveFailed) {
                    SaveRescue(model, onCopy = { clipboard.setText(AnnotatedString(model.content)) })
                }
                key(model.document) {
                    Box(Modifier.weight(1f).fillMaxWidth()) {
                        SourceEditor(
                            model.content,
                            enabled = !model.busy && !readOnly && !model.updateLocked,
                            codeSpans = codeHighlights?.sourceSpans.orEmpty(),
                            visible = !preview && !readOnly && !settings,
                            modifier = Modifier.fillMaxSize(),
                            findOpen = model.findOpen,
                            findQuery = model.findQuery,
                            onFindQueryChange = model::updateFindQuery,
                            onFindClose = model::closeFind,
                            onFindOpen = model::openFind,
                            onBlur = model::retrySave,
                            onComposition = model::composing,
                            onEdit = model::edit,
                            imageSelectionSource = imageSelectionSource,
                            onPasteImage = { uri ->
                                if (uri == null) {
                                    model.reportText(R.string.clipboard_single_image)
                                } else if (model.canInsertImage) {
                                    model.beginImage(
                                        imageSelectionSource.selection(model.content),
                                        uri
                                    ) {}
                                }
                            },
                            outlineTarget = model.outlineTarget,
                            onOutlineTargetConsumed = model::consumeOutlineTarget
                        )
                        if (preview || readOnly) {
                            val native = model.imageGateway?.takeIf { !model.updateLocked }
                            val saved = model.selected?.takeIf { it.optString("content") == model.content }
                            val attachments = model.state.optJSONObject("attachments")
                            val owner = PreviewOwner(
                                profile?.optString("id"),
                                saved?.nullableString("id"),
                                saved?.nullableString("generation"),
                                attachments?.optString("selection_revision"),
                                model.state.nullableString("share_session")
                            )
                            val images = rememberPreviewImages(native, owner, attachments?.optString("revision"))
                            MarkdownPreview(
                                model.content,
                                editable = !readOnly && !model.busy && !model.updateLocked,
                                codeHighlights = codeHighlights,
                                modifier = Modifier.fillMaxSize(),
                                images = images,
                                imageGateway = native,
                                onTask = model::toggleTask,
                                onLink = onLink
                            )
                        }
                    }
                }
            } else if (bootstrap != null && model.searchQuery.isBlank()) {
                BootstrapNotice(model, bootstrap)
            } else {
                NoteList(
                    model,
                    deviceHasInternetRoute,
                    onOpen = { note ->
                        preview = false
                        model.open(note)
                    },
                    onOpenSearch = { hit ->
                        preview = false
                        model.openSearchHit(hit)
                    }
                )
            }
        }
    }
    model.leaveImages?.let { confirmation ->
        MemoAlertDialog(
            onDismissRequest = { model.finishLeaveImages(false) },
            title = { Text(stringResource(R.string.leave_images_title)) },
            text = { Text(stringResource(R.string.leave_images_help, confirmation.count)) },
            confirmButton = {
                TextButton(onClick = {
                    val source = model.finishLeaveImages(false)
                    if (source != null) {
                        scope.launch {
                            model.export(source)?.let { exporter.launch(it.getString("filename")) }
                        }
                    }
                }) { Text(stringResource(R.string.export_zip)) }
            },
            dismissButton = {
                TextButton(onClick = { model.finishLeaveImages(false) }) { Text(stringResource(R.string.cancel)) }
                TextButton(
                    onClick = { model.finishLeaveImages(true) }
                ) { Text(stringResource(R.string.leave_images_continue)) }
            }
        )
    }
    model.imageCopyConfirmation?.let { confirmation ->
        MemoAlertDialog(
            onDismissRequest = { model.finishImageCopy(false) },
            title = { Text(stringResource(R.string.image_copy_incomplete)) },
            text = { Text(stringResource(R.string.image_copy_help, confirmation.ids.length(), confirmation.missing)) },
            confirmButton = {
                TextButton(onClick = { model.finishImageCopy(true) }) { Text(stringResource(R.string.image_copy_text)) }
            },
            dismissButton = {
                TextButton(onClick = { model.finishImageCopy(false) }) { Text(stringResource(R.string.skip_import)) }
            }
        )
    }
    model.imageExportConfirmation?.let { confirmation ->
        MemoAlertDialog(
            onDismissRequest = { model.finishImageExportConfirmation(false) },
            title = { Text(stringResource(R.string.image_export_incomplete)) },
            text = {
                Text(
                    if (confirmation.overBudget) {
                        stringResource(
                            R.string.image_export_budget
                        )
                    } else {
                        stringResource(R.string.image_export_missing, confirmation.missing)
                    }
                )
            },
            confirmButton = {
                TextButton(
                    onClick = { model.finishImageExportConfirmation(true) }
                ) { Text(stringResource(R.string.export_text_only)) }
            },
            dismissButton = {
                TextButton(
                    onClick = { model.finishImageExportConfirmation(false) }
                ) { Text(stringResource(R.string.cancel)) }
            }
        )
    }
    importTarget?.let { target ->
        val destination = profile?.takeIf { it.optString("id") == target }
        MemoAlertDialog(
            onDismissRequest = { importTarget = null },
            title = { Text(stringResource(R.string.import_note)) },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    if (destination == null) {
                        Text(stringResource(R.string.error_session))
                    } else {
                        Text(profileLabel(destination), fontWeight = FontWeight.SemiBold)
                        Text(stringResource(R.string.import_file_requirement))
                        if (destination.optString("kind") == "account") {
                            Text(stringResource(R.string.import_cloud_help))
                        }
                    }
                }
            },
            confirmButton = {
                TextButton(
                    enabled = destination != null,
                    onClick = {
                        importTarget = null
                        if (model.state.optJSONObject("profile")?.optString("id") == target) {
                            launchImport()
                        } else {
                            model.reportText(R.string.error_session)
                        }
                    }
                ) { Text(stringResource(R.string.choose_import_file)) }
            },
            dismissButton = {
                TextButton(onClick = { importTarget = null }) { Text(stringResource(R.string.cancel)) }
            }
        )
    }
    if (settings) AccountSettings(model, initialTab = settingsTab, onExport = export) { settings = false }
    IncomingSheet(model, imageSelectionSource) {
        settings = false
        more = false
        preview = false
        outlineSheet = false
        statusDetails = false
    }
    if (statusDetails) {
        StatusDetails(model, onSpace = {
            statusDetails = false
            openSettings("spaces")
        }) { statusDetails = false }
    }
    purgeTarget?.let { target ->
        MemoAlertDialog(
            onDismissRequest = { purgeTarget = null },
            title = { Text(stringResource(R.string.purge_confirm)) },
            text = { Text(stringResource(R.string.purge_help)) },
            confirmButton = {
                Button(
                    onClick = {
                        purgeTarget = null
                        model.purge(target)
                    },
                    colors = ButtonDefaults.buttonColors(
                        containerColor = MaterialTheme.colorScheme.error,
                        contentColor = MaterialTheme.colorScheme.onError
                    )
                ) {
                    MemoIcon(R.drawable.ic_ui_trash_2)
                    Spacer(Modifier.width(8.dp))
                    Text(stringResource(R.string.purge_note))
                }
            },
            dismissButton = { TextButton(onClick = { purgeTarget = null }) { Text(stringResource(R.string.cancel)) } }
        )
    }
    purgeBatchTarget?.let { targets ->
        MemoAlertDialog(
            onDismissRequest = { purgeBatchTarget = null },
            title = { Text(stringResource(R.string.purge_confirm_batch, targets.size)) },
            text = { Text(stringResource(R.string.purge_help)) },
            confirmButton = {
                Button(
                    onClick = {
                        purgeBatchTarget = null
                        model.purgeNotes(targets)
                    },
                    colors = ButtonDefaults.buttonColors(
                        containerColor = MaterialTheme.colorScheme.error,
                        contentColor = MaterialTheme.colorScheme.onError
                    )
                ) {
                    MemoIcon(R.drawable.ic_ui_trash_2)
                    Spacer(Modifier.width(8.dp))
                    Text(stringResource(R.string.purge_note))
                }
            },
            dismissButton = {
                TextButton(onClick = { purgeBatchTarget = null }) {
                    Text(stringResource(R.string.cancel))
                }
            }
        )
    }
    if (outlineSheet) {
        OutlineSheet(
            model.headings,
            onHeadingClick = { heading ->
                outlineSheet = false
                if (preview) preview = false
                model.requestOutlineJump(heading.line)
            },
            onDismiss = { outlineSheet = false }
        )
    }
    model.message?.let { message ->
        MemoAlertDialog(
            onDismissRequest = model::dismissMessage,
            title = { Text(stringResource(R.string.notice)) },
            text = { Text(message.resolve(context)) },
            confirmButton = { TextButton(onClick = model::dismissMessage) { Text(stringResource(R.string.okay)) } }
        )
    }
}

/** Keep the underlying scroll and native undo state, but place and expose only the active screen. */
private fun Modifier.coveredBySettings(covered: Boolean): Modifier {
    if (!covered) return this
    return clearAndSetSemantics {}.layout { measurable, constraints ->
        val page = measurable.measure(constraints)
        layout(page.width, page.height) {}
    }
}

@Composable
private fun BootstrapNotice(model: MemoModel, bootstrap: JSONObject) {
    val phase = bootstrap.optString("phase")
    val label = when (phase) {
        "downloading" -> R.string.bootstrap_downloading
        "catching_up" -> if (bootstrap.optString("mode") == "legacy_pull") {
            R.string.bootstrap_legacy
        } else {
            R.string.bootstrap_catching_up
        }
        "retry_wait" -> R.string.bootstrap_retry_wait
        "paused" -> R.string.bootstrap_paused
        "failed" -> R.string.bootstrap_failed
        else -> R.string.bootstrap_preparing
    }
    Column(Modifier.fillMaxWidth().padding(24.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Text(stringResource(R.string.bootstrap_title), style = MaterialTheme.typography.titleLarge)
        Text(stringResource(label))
        if (phase == "retry_wait" || phase == "paused" || phase == "failed") {
            TextButton(onClick = { model.sync() }, enabled = !model.busy) {
                Text(stringResource(R.string.bootstrap_retry))
            }
        }
        TextButton(onClick = { model.cancelBootstrap() }, enabled = !model.busy) {
            Text(stringResource(R.string.bootstrap_cancel))
        }
    }
}

@Composable
private fun NoteList(
    model: MemoModel,
    online: Boolean,
    onOpen: (JSONObject) -> Unit,
    onOpenSearch: (JSONObject) -> Unit
) {
    if (model.trash) {
        TrashSearchField(model)
        NoteItems(model, onOpen)
    } else {
        GlobalSearchEntry(model, online, onOpen, onOpenSearch)
    }
}

/** 回收站视图保留原有单空间过滤；全局搜索以「包含回收站」勾选覆盖已删除笔记。 */
@Composable
private fun TrashSearchField(model: MemoModel) {
    TextField(
        value = model.query, onValueChange = model::search,
        enabled = !model.busy,
        placeholder = { Text(stringResource(R.string.search_trash)) },
        leadingIcon = { MemoIcon(R.drawable.ic_ui_search) },
        trailingIcon = if (model.query.isNotEmpty()) {
            {
                MemoIconButton(
                    R.drawable.ic_ui_x,
                    stringResource(R.string.clear_search),
                    !model.busy
                ) { model.search("") }
            }
        } else {
            null
        },
        colors = TextFieldDefaults.colors(
            focusedContainerColor = MaterialTheme.colorScheme.surface,
            unfocusedContainerColor = MaterialTheme.colorScheme.surface,
            focusedIndicatorColor = androidx.compose.ui.graphics.Color.Transparent,
            unfocusedIndicatorColor = androidx.compose.ui.graphics.Color.Transparent
        ),
        shape = RoundedCornerShape(12.dp), singleLine = true,
        modifier = Modifier.fillMaxWidth().padding(horizontal = 24.dp, vertical = 12.dp)
    )
}

/** 全局搜索入口：M3 DockedSearchBar + 固定范围常驻提示 + 高亮结果列表。 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun GlobalSearchEntry(
    model: MemoModel,
    online: Boolean,
    onOpen: (JSONObject) -> Unit,
    onOpenSearch: (JSONObject) -> Unit
) {
    var active by rememberSaveable { mutableStateOf(false) }
    val focusManager = LocalFocusManager.current
    BackHandler(active) {
        active = false
        focusManager.clearFocus()
    }
    Box(Modifier.fillMaxWidth().padding(horizontal = 16.dp), contentAlignment = Alignment.TopCenter) {
        DockedSearchBar(
            inputField = {
                SearchBarDefaults.InputField(
                    query = model.searchQuery,
                    onQueryChange = { model.searchNotes(it) },
                    onSearch = {
                        active = false
                        focusManager.clearFocus()
                    },
                    expanded = active,
                    onExpandedChange = { active = it },
                    modifier = Modifier.fillMaxWidth(),
                    placeholder = { Text(stringResource(R.string.search_notes)) },
                    leadingIcon = { MemoIcon(R.drawable.ic_ui_search) },
                    trailingIcon = if (model.searchQuery.isNotEmpty()) {
                        {
                            IconButton(onClick = { model.searchNotes("") }) {
                                Icon(
                                    painterResource(R.drawable.ic_ui_x),
                                    contentDescription = stringResource(R.string.clear_search),
                                    tint = MaterialTheme.colorScheme.onSurfaceVariant
                                )
                            }
                        }
                    } else {
                        null
                    }
                )
            },
            expanded = active,
            onExpandedChange = { active = it },
            modifier = Modifier.widthIn(max = 720.dp).fillMaxWidth()
        ) {
            val profile = model.state.optJSONObject("profile")
            val scopeHint = if (profile?.optString("kind") == "account") R.string.search_scope_hint else R.string.search_scope_hint_local
            Text(
                stringResource(scopeHint),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.fillMaxWidth().padding(horizontal = 24.dp, vertical = 6.dp)
            )
            if (model.searchQuery.isBlank()) {
                Text(
                    stringResource(R.string.search_start_hint),
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.fillMaxWidth().padding(horizontal = 24.dp, vertical = 16.dp)
                )
            } else {
                SearchResults(model, onOpenSearch)
            }
        }
    }
    if (!active) {
        RefreshableNotes(model, online) { NoteItems(model, onOpen) }
    }
}

@Composable
private fun ColumnScope.SearchResults(model: MemoModel, onOpenSearch: (JSONObject) -> Unit) {
    if (model.searchError) {
        Column(
            Modifier.fillMaxWidth().padding(horizontal = 24.dp, vertical = 16.dp),
            verticalArrangement = Arrangement.spacedBy(4.dp)
        ) {
            Text(
                stringResource(R.string.search_failed_hint),
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.error
            )
            TextButton(onClick = model::retrySearch) { Text(stringResource(R.string.search_retry)) }
        }
        return
    }
    if (model.searchLoading && model.searchHits.isEmpty()) {
        Box(Modifier.fillMaxWidth().padding(24.dp), contentAlignment = Alignment.Center) {
            CircularProgressIndicator()
        }
        return
    }
    if (model.searchTruncated) {
        Text(
            stringResource(R.string.search_truncated),
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.fillMaxWidth().padding(horizontal = 24.dp, vertical = 8.dp)
        )
    }
    if (model.searchHits.isEmpty()) {
        Box(Modifier.fillMaxWidth().padding(32.dp), contentAlignment = Alignment.Center) {
            Text(stringResource(R.string.no_results), color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    } else {
        LazyColumn(Modifier.fillMaxWidth().weight(1f), contentPadding = PaddingValues(bottom = 24.dp)) {
            items(model.searchHits, key = { it.getString("profile_id") to it.getString("note_id") }) { hit ->
                SearchResultItem(hit, model.searchSources[hit.optString("profile_id")]) { onOpenSearch(hit) }
                HorizontalDivider(
                    Modifier.padding(horizontal = 24.dp),
                    color = MaterialTheme.colorScheme.outlineVariant
                )
            }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun SearchResultItem(hit: JSONObject, source: String?, onClick: () -> Unit) {
    val highlightStyle = SpanStyle(
        fontWeight = FontWeight.SemiBold,
        background = MaterialTheme.colorScheme.primaryContainer.copy(alpha = 0.55f)
    )
    val title = hit.optString("title")
    val titleText = hit.optJSONArray("title_segments")?.let { segmentsToAnnotated(it, highlightStyle) }
        ?: AnnotatedString(if (title.isBlank()) stringResource(R.string.untitled) else title)
    val snippetText = hit.optJSONArray("segments")?.let { segmentsToAnnotated(it, highlightStyle) }
        ?: AnnotatedString(hit.optString("snippet"))
    Column(
        Modifier.fillMaxWidth().clickable(onClick = onClick).padding(horizontal = 16.dp, vertical = 12.dp)
    ) {
        Text(titleText, style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
        if (snippetText.isNotEmpty()) {
            Text(
                snippetText,
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.padding(top = 4.dp)
            )
        }
        FlowRow(
            Modifier.padding(top = 8.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalArrangement = Arrangement.spacedBy(4.dp)
        ) {
            Text(
                stringResource(R.string.search_hits, hit.optInt("hit_count")),
                style = MaterialTheme.typography.labelSmall,
                color = MaterialTheme.colorScheme.primary
            )
            Text(
                formattedTime(hit.optString("updated_at")),
                style = MaterialTheme.typography.labelSmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant
            )
            Text(
                source ?: stringResource(
                    if (hit.optString("space_kind") == "account") R.string.search_source_account else R.string.search_source_local
                ),
                style = MaterialTheme.typography.labelSmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant
            )
            if (hit.optBoolean("deleted")) {
                Text(
                    stringResource(R.string.trash),
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.error
                )
            }
        }
    }
}

private fun segmentsToAnnotated(segments: JSONArray, highlightStyle: SpanStyle): AnnotatedString = buildAnnotatedString {
    for (index in 0 until segments.length()) {
        val segment = segments.getJSONObject(index)
        val text = segment.getString("text")
        if (segment.optBoolean("hit")) {
            withStyle(highlightStyle) { append(text) }
        } else {
            append(text)
        }
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun NoteItems(model: MemoModel, onOpen: (JSONObject) -> Unit) {
    if (model.notes.isEmpty()) {
        // An empty list still needs a nested scroll source for the first manual sync.
        Box(
            Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(32.dp),
            contentAlignment = Alignment.Center
        ) {
            Text(
                stringResource(
                    when {
                        model.query.isNotEmpty() -> R.string.no_results
                        model.trash -> R.string.empty_trash
                        else -> R.string.empty_notes_quiet
                    }
                ),
                color = MaterialTheme.colorScheme.onSurfaceVariant
            )
        }
    } else {
        LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 96.dp)) {
            items(model.notes, key = { it.getString("id") }) { note ->
                SwipeNote(
                    modifier = Modifier.padding(horizontal = 12.dp, vertical = 2.dp),
                    enabled = !model.trash && !model.selecting && !model.busy &&
                        model.state.optJSONObject("profile")?.optBoolean("read_only") != true,
                    onTrash = { model.trashNotes(listOf(note), mergeUndo = true) }
                ) {
                    Row(
                        Modifier.fillMaxWidth().combinedClickable(
                            enabled = !model.busy,
                            onLongClick = { model.toggleSelection(note.getString("id")) },
                            onClick = {
                                if (model.selecting) {
                                    model.toggleSelection(
                                        note.getString("id")
                                    )
                                } else {
                                    onOpen(note)
                                }
                            }
                        ).semantics { if (model.selecting) selected = note.optString("id") in model.selection }
                            .background(
                                if (note.optString("id") in model.selection) {
                                    MaterialTheme.colorScheme.primaryContainer
                                } else {
                                    MaterialTheme.colorScheme.background
                                }
                            )
                            .padding(horizontal = 12.dp, vertical = 14.dp)
                    ) {
                        if (model.selecting) {
                            Box(Modifier.width(36.dp).padding(top = 2.dp)) {
                                Checkbox(
                                    enabled = !model.busy,
                                    checked = note.optString("id") in model.selection,
                                    onCheckedChange = null,
                                    modifier = Modifier.size(22.dp)
                                )
                            }
                        }
                        Column(Modifier.weight(1f)) {
                            Text(
                                if (note.optString(
                                        "content"
                                    ).isBlank()
                                ) {
                                    stringResource(R.string.untitled)
                                } else {
                                    note.optString("title")
                                },
                                style = MaterialTheme.typography.titleMedium,
                                fontWeight = FontWeight.Medium,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis
                            )
                            val excerpt = noteExcerpt(note.optString("content"))
                            if (excerpt.isNotEmpty()) {
                                Text(
                                    excerpt,
                                    style = MaterialTheme.typography.bodyMedium,
                                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                    modifier = Modifier.padding(top = 8.dp)
                                )
                            }
                            Row(Modifier.padding(top = 8.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                when (note.optString("purge_state")) {
                                    "pending" -> Text(
                                        stringResource(R.string.purge_pending),
                                        style = MaterialTheme.typography.labelSmall
                                    )
                                    "rejected" -> Text(
                                        stringResource(R.string.purge_rejected),
                                        style = MaterialTheme.typography.labelSmall
                                    )
                                }
                                Text(
                                    formattedTime(note.optString("updated_at")),
                                    style = MaterialTheme.typography.labelSmall,
                                    color = MaterialTheme.colorScheme.onSurfaceVariant
                                )
                                if (!note.isNull(
                                        "conflict"
                                    )
                                ) {
                                    Text(
                                        stringResource(R.string.conflict_copy),
                                        style = MaterialTheme.typography.labelSmall,
                                        color = MaterialTheme.colorScheme.error
                                    )
                                }
                            }
                        }
                    }
                }
                HorizontalDivider(
                    Modifier.padding(horizontal = 24.dp),
                    color = MaterialTheme.colorScheme.outlineVariant
                )
            }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun NewNoteButton(enabled: Boolean, onClick: () -> Unit) {
    val label = stringResource(R.string.new_note_quiet)
    TooltipBox(
        positionProvider = TooltipDefaults.rememberPlainTooltipPositionProvider(),
        tooltip = { PlainTooltip { Text(label) } },
        state = rememberTooltipState()
    ) {
        FloatingActionButton(
            onClick = { if (enabled) onClick() },
            modifier = Modifier.navigationBarsPadding(),
            containerColor = MaterialTheme.colorScheme.primary,
            contentColor = MaterialTheme.colorScheme.onPrimary,
            shape = RoundedCornerShape(20.dp)
        ) {
            Icon(
                androidx.compose.ui.res.painterResource(R.drawable.ic_ui_plus),
                contentDescription = label,
                modifier = Modifier.size(24.dp)
            )
        }
    }
}

@Composable
@OptIn(ExperimentalLayoutApi::class)
private fun SaveRescue(model: MemoModel, onCopy: () -> Unit) {
    Column(
        Modifier.fillMaxWidth().background(
            MaterialTheme.colorScheme.errorContainer
        ).padding(horizontal = 16.dp, vertical = 8.dp)
    ) {
        Text(
            stringResource(R.string.save_failed),
            color = MaterialTheme.colorScheme.onErrorContainer,
            style = MaterialTheme.typography.bodySmall
        )
        FlowRow {
            TextButton(onClick = model::retrySave) { Text(stringResource(R.string.retry_save)) }
            TextButton(onClick = onCopy) { Text(stringResource(R.string.copy_rescue)) }
            TextButton(onClick = model::copyAsNewNote) { Text(stringResource(R.string.save_as_new)) }
        }
    }
}

@Composable
private fun AttentionBanner(model: MemoModel, onSettings: (String) -> Unit) {
    val sync = model.state.optJSONObject("sync")?.optString("state")
    val volatile = model.state.has("credential_persistent") && !model.state.optBoolean("credential_persistent") &&
        model.state.optJSONObject("profile")?.optString("kind") == "account"
    val resource = when {
        sync == "auth_required" -> R.string.cloud_auth
        sync == "recovery_required" -> R.string.cloud_recovery
        volatile -> R.string.credential_volatile
        sync == "error" -> R.string.cloud_error
        else -> null
    }
    if (resource != null) {
        Row(
            Modifier.fillMaxWidth().clickable {
                if (sync == "error") {
                    model.sync()
                } else {
                    onSettings(
                        if (sync == "recovery_required") "transfer" else "spaces"
                    )
                }
            }
                .background(MaterialTheme.colorScheme.errorContainer).padding(horizontal = 24.dp, vertical = 12.dp),
            horizontalArrangement = Arrangement.spacedBy(12.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            MemoIcon(R.drawable.ic_ui_circle_alert, tint = MaterialTheme.colorScheme.onErrorContainer)
            Text(
                stringResource(resource),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onErrorContainer
            )
        }
    }
}

@Composable
private fun OfflineEditingNotice(onStatus: () -> Unit) {
    val colors = MaterialTheme.colorScheme
    Row(
        Modifier.fillMaxWidth().background(colors.surfaceVariant)
            .clickable(onClickLabel = stringResource(R.string.status_details), onClick = onStatus)
            .padding(horizontal = 24.dp, vertical = 8.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        MemoIcon(R.drawable.ic_ui_cloud_off, tint = colors.onSurfaceVariant)
        Text(
            stringResource(R.string.cloud_offline),
            style = MaterialTheme.typography.bodySmall,
            color = colors.onSurfaceVariant
        )
    }
}

@Composable
private fun editorSaveNotice(model: MemoModel): String? = when {
    model.saveFailed -> stringResource(R.string.save_failed_short)
    model.selected == null -> stringResource(R.string.draft_short)
    else -> null
}

private fun cloudIcon(sync: JSONObject?, showSynced: Boolean = false): Int = when (sync?.optString("state")) {
    "synced" -> if (showSynced) R.drawable.ic_ui_cloud_check else R.drawable.ic_ui_cloud
    "local" -> R.drawable.ic_ui_file_text
    "offline" -> R.drawable.ic_ui_cloud_off
    "auth_required", "recovery_required", "error" -> R.drawable.ic_ui_circle_alert
    else -> R.drawable.ic_ui_cloud
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun StatusDetails(model: MemoModel, onSpace: () -> Unit, onClose: () -> Unit) {
    val context = LocalContext.current
    val sync = model.state.optJSONObject("sync")
    val account = model.state.optJSONObject("profile")?.optString("kind") == "account"
    MemoAlertDialog(
        onDismissRequest = onClose,
        title = {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Text(stringResource(R.string.status_details), modifier = Modifier.weight(1f))
                MemoIconButton(R.drawable.ic_ui_x, stringResource(R.string.close), onClick = onClose)
            }
        },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(16.dp)) {
                Text(shortProfileLabel(model.state.optJSONObject("profile")), color = MaterialTheme.colorScheme.primary)
                Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Text(stringResource(R.string.local_status), style = MaterialTheme.typography.labelMedium)
                    Text(
                        model.localStatus.resolve(context),
                        color = if (model.saveFailed) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurface
                    )
                }
                HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
                Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Text(stringResource(R.string.cloud_status), style = MaterialTheme.typography.labelMedium)
                    Text(cloudLabel(sync))
                }
                if (account) {
                    Text(
                        stringResource(R.string.last_sync, formattedTime(sync?.optString("last_success"))),
                        style = MaterialTheme.typography.bodySmall
                    )
                    model.state.optJSONObject("attachments")?.let { images ->
                        Text(
                            stringResource(
                                R.string.attachment_queue,
                                images.optInt("uploads"),
                                images.optInt("downloads"),
                                images.optInt("stalled")
                            )
                        )
                        if (images.optBoolean("insert") && images.optInt("downloads") > 0) {
                            TextButton(onClick = model::retryAttachmentDownloads, enabled = !model.busy) {
                                Text(stringResource(R.string.attachment_retry_downloads))
                            }
                        }
                    }
                }
                sync?.optJSONObject("error")?.let {
                    Text(stringResource(errorResource(it.optString("code"))), color = MaterialTheme.colorScheme.error)
                }
            }
        },
        confirmButton = {
            FlowRow(
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp)
            ) {
                OutlinedButton(
                    onClick = onSpace,
                    enabled = !model.busy
                ) { Text(stringResource(R.string.space_settings)) }
                if (account) {
                    Button(
                        onClick = model::sync,
                        enabled = !model.busy
                    ) { Text(stringResource(R.string.sync)) }
                }
            }
        }
    )
}

@Composable
private fun ConflictInfo(note: JSONObject?) {
    val conflict = note?.optJSONObject("conflict") ?: return
    var details by remember { mutableStateOf(false) }
    val reason = stringResource(
        if (conflict.optString("reason") == "stale_delete") R.string.stale_delete else R.string.conflict_copy
    )
    Row(
        Modifier.fillMaxWidth().clickable {
            details = true
        }.background(MaterialTheme.colorScheme.errorContainer).padding(horizontal = 24.dp, vertical = 12.dp),
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        MemoIcon(R.drawable.ic_ui_circle_alert, tint = MaterialTheme.colorScheme.onErrorContainer)
        Text(reason, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onErrorContainer)
    }
    if (details) {
        MemoAlertDialog(onDismissRequest = {
            details = false
        }, title = { Text(stringResource(R.string.conflict_copy)) }, text = {
            Text(
                stringResource(
                    R.string.conflict_details,
                    reason,
                    conflict.optString("source_note_id"),
                    conflict.optString("source_device_name"),
                    formattedTime(conflict.optString("detected_at"))
                )
            )
        }, confirmButton = { TextButton(onClick = { details = false }) { Text(stringResource(R.string.done)) } })
    }
}

@Composable
internal fun cloudLabel(sync: JSONObject?): String = when (sync?.optString("state")) {
    "local" -> stringResource(R.string.cloud_local)
    "pending" -> pluralStringResource(R.plurals.cloud_pending, sync.optInt("pending"), sync.optInt("pending"))
    "syncing" -> stringResource(R.string.cloud_syncing)
    "synced" -> stringResource(R.string.cloud_synced, formattedTime(sync.optString("last_success")))
    "offline" -> stringResource(R.string.cloud_offline)
    "auth_required" -> stringResource(R.string.cloud_auth)
    "recovery_required" -> stringResource(R.string.cloud_recovery)
    "error" -> stringResource(R.string.cloud_error)
    else -> stringResource(R.string.cloud_opening)
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun OutlineSheet(
    headings: List<OutlineHeading>,
    onHeadingClick: (OutlineHeading) -> Unit,
    onDismiss: () -> Unit
) {
    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = false)
    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = sheetState) {
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 20.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            Text(
                stringResource(R.string.outline_title),
                style = MaterialTheme.typography.titleLarge,
                modifier = Modifier.weight(1f)
            )
            MemoIconButton(R.drawable.ic_ui_x, stringResource(R.string.close), onClick = onDismiss)
        }
        if (headings.isEmpty()) {
            Box(Modifier.fillMaxWidth().padding(32.dp), contentAlignment = Alignment.Center) {
                Text(stringResource(R.string.outline_empty), color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        } else {
            LazyColumn(Modifier.fillMaxWidth().fillMaxHeight(0.7f).padding(bottom = 24.dp)) {
                items(headings, key = { it.line }) { heading ->
                    TextButton(
                        onClick = { onHeadingClick(heading) },
                        modifier = Modifier.fillMaxWidth().padding(horizontal = 12.dp)
                    ) {
                        Text(
                            heading.label,
                            Modifier.padding(start = ((heading.level - 1) * 16).dp),
                            style = MaterialTheme.typography.bodyLarge,
                            textAlign = TextAlign.Start,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis
                        )
                    }
                }
            }
        }
    }
}
