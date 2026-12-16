package app.djhx.memo

import android.os.Build
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.selection.selectable
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import org.json.JSONObject

private data class AuthDraft(
    val server: String,
    val username: String = "",
    val password: String = "",
    val invite: String = "",
    val device: String = "${Build.MANUFACTURER} ${Build.MODEL}"
)

/** 分组设置及定向入口，返回至调用层。切换、复制和授权仍经 model/core 校验。 */
@Composable
@Suppress("CyclomaticComplexMethod")
fun AccountSettings(model: MemoModel, initialTab: String = "display", onExport: () -> Unit = {}, onClose: () -> Unit) {
    val store = LocalPresentation.current
    val profile = model.state.optJSONObject("profile")
    val profileId = profile?.optString("id")
    val isAccount = profile?.optString("kind") == "account"
    var pages by rememberSaveable(initialTab) { mutableStateOf(listOf(SettingsPage.fromEntry(initialTab))) }
    val page = pages.last()
    val navigate: (SettingsPage) -> Unit = { pages = pages + it }
    val dataActions = DataSettingsAccess(
        modelBusy = model.busy,
        bootstrapPending = model.bootstrap != null,
        filesBusy = LocalBackupFiles.current?.busy == true
    )
    val scroll = SettingsPage.entries.map { rememberLazyListState() }
    val formScroll = rememberLazyListState()
    var register by remember { mutableStateOf(false) }
    var authVisible by remember { mutableStateOf(false) }
    var reauth by remember { mutableStateOf(false) }
    var reauthProfileId by remember { mutableStateOf<String?>(null) }
    var authRequest by remember { mutableIntStateOf(0) }
    val needsAuth = isAccount && model.state.optJSONObject("sync")?.optString("state") == "auth_required"
    val local = profile?.optString("kind") == "local"
    val accountCanInsertImages = isAccount && !needsAuth &&
        model.state.optJSONObject("attachments")?.optBoolean("insert") == true
    val canShowImageUsage = local || accountCanInsertImages
    val imageUsage = if (page == SettingsPage.SPACES && profileId != null && canShowImageUsage) {
        rememberImageUsagePanel(model, profileId, local)
    } else {
        null
    }
    val shareBinding = model.shareBinding()
    var shareManager by remember(shareBinding) { mutableStateOf(false) }

    var about by remember { mutableStateOf(false) }
    var draft by remember(profileId) {
        mutableStateOf(
            AuthDraft(
                profile?.nullableString("server_url") ?: store.serverDraft,
                profile?.nullableString("username").orEmpty()
            )
        )
    }
    var importSource by remember { mutableStateOf<JSONObject?>(null) }
    var revoke by remember { mutableStateOf<JSONObject?>(null) }
    var forget by remember { mutableStateOf<JSONObject?>(null) }
    var deviceDetails by remember { mutableStateOf<JSONObject?>(null) }
    val profiles = model.state.optJSONArray("profiles")?.objects().orEmpty()
    LaunchedEffect(profileId) {
        // A saved form belongs to its original account; changing spaces abandons it.
        if (reauthProfileId != null && reauthProfileId != profileId) {
            authVisible = false
            reauth = false
            reauthProfileId = null
            authRequest++
            draft = AuthDraft(store.serverDraft)
        }
    }
    LaunchedEffect(page, profileId) {
        if (page == SettingsPage.DEVICES && isAccount) model.loadDevices()
    }
    val back: () -> Unit = {
        when {
            shareManager -> shareManager = false
            model.busy -> Unit
            authVisible -> {
                authVisible = false
                reauth = false
                reauthProfileId = null
                authRequest++
                draft = draft.copy(password = "", invite = "")
            }
            pages.size > 1 -> pages = pages.dropLast(1)
            else -> onClose()
        }
    }
    val login: (Boolean) -> Unit = { again ->
        reauth = again
        reauthProfileId = if (again) profileId else null
        authVisible = true
        register = false
        authRequest++
        draft = if (again) {
            AuthDraft(profile?.nullableString("server_url").orEmpty(), profile?.nullableString("username").orEmpty())
        } else {
            AuthDraft(store.serverDraft)
        }
    }
    // Share the Activity's insets from the first frame. A second window can remeasure
    // after first draw, moving content by the status bar height and exposing the list.
    BackHandler(onBack = back)
    val title = stringResource(if (authVisible) R.string.settings_spaces else page.title)
    Box(Modifier.semantics { paneTitle = title }) {
        Surface(color = MaterialTheme.colorScheme.background, modifier = Modifier.fillMaxSize()) {
            Column(Modifier.fillMaxSize().safeDrawingPadding()) {
                if (shareManager && shareBinding != null) {
                    SharePanel(
                        model,
                        ShareTarget(shareBinding, title = shortProfileLabel(profile))
                    ) { shareManager = false }
                    return@Column
                }
                Row(
                    Modifier.fillMaxWidth().heightIn(min = 64.dp).padding(horizontal = 8.dp),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    MemoIconButton(
                        R.drawable.ic_ui_arrow_left,
                        stringResource(
                            when {
                                authVisible -> R.string.close
                                pages.size > 1 -> R.string.back
                                else -> R.string.close_settings
                            }
                        ),
                        enabled = !model.busy,
                        onClick = back
                    )
                    Text(
                        title,
                        style = MaterialTheme.typography.titleLarge,
                        modifier = Modifier.weight(1f).padding(start = 8.dp)
                    )
                }
                LazyColumn(
                    Modifier.weight(1f),
                    state = if (authVisible) formScroll else scroll[page.ordinal],
                    contentPadding = PaddingValues(16.dp),
                    verticalArrangement = Arrangement.spacedBy(16.dp)
                ) {
                    if (authVisible) {
                        item(key = "login") {
                            AuthFields(
                                draft,
                                register,
                                !model.busy,
                                reauth,
                                onDraft = { next ->
                                    if (next.server != draft.server) store.serverDraft = next.server
                                    draft = next
                                },
                                onRegister = { if (!model.busy) register = !register },
                                onSubmit = {
                                    if (reauth && reauthProfileId != profileId) return@AuthFields
                                    val request = ++authRequest
                                    model.authenticate(
                                        register,
                                        draft.server.trim(),
                                        draft.username.trim(),
                                        draft.password,
                                        draft.invite,
                                        draft.device.trim()
                                    ) {
                                        if (request == authRequest) {
                                            authVisible = false
                                            reauth = false
                                            reauthProfileId = null
                                            draft = draft.copy(password = "", invite = "")
                                        }
                                    }
                                    draft = draft.copy(password = "", invite = "")
                                }
                            )
                        }
                    } else {
                        when (page) {
                            SettingsPage.OVERVIEW -> item { SettingsOverview(model, navigate) { about = true } }
                            SettingsPage.UPDATES -> item { UpdateSettings(model) }
                            SettingsPage.SPACES -> {
                                item { SectionTitle(R.string.current_space_short) }
                                profiles.forEach { saved ->
                                    item(key = "profile-${saved.optString("id")}") {
                                        ProfileRow(saved, saved.optString("id") == profileId, !model.busy) {
                                            model.switchProfile(saved.getString("id"))
                                        }
                                    }
                                }
                                item {
                                    TextButton(enabled = !model.busy, onClick = { login(false) }) {
                                        MemoIcon(R.drawable.ic_ui_plus)
                                        Spacer(Modifier.width(12.dp))
                                        Text(stringResource(R.string.add_account))
                                    }
                                }
                                item(key = "summary-$profileId") {
                                    SettingsGroup {
                                        if (isAccount) SyncSummary(model.state.optJSONObject("sync"))
                                        if (needsAuth) {
                                            Button(
                                                onClick = { login(true) },
                                                enabled = !model.busy,
                                                modifier = Modifier.padding(horizontal = 16.dp)
                                            ) { Text(stringResource(R.string.sign_in_again)) }
                                        }
                                        if (imageUsage != null) {
                                            if (isAccount) SettingsDivider()
                                            ImageStorageSettings(imageUsage)
                                        }
                                        if (isAccount && shareBinding != null) {
                                            SettingsDivider()
                                            SettingsRow(
                                                R.drawable.ic_ui_link_2,
                                                stringResource(R.string.share_manage),
                                                !model.busy
                                            ) {
                                                shareManager = true
                                            }
                                        }
                                    }
                                }
                                if (isAccount) {
                                    item {
                                        TextButton(
                                            onClick = model::logout,
                                            enabled = !model.busy,
                                            colors = ButtonDefaults.textButtonColors(
                                                contentColor = MaterialTheme.colorScheme.error
                                            )
                                        ) {
                                            MemoIcon(R.drawable.ic_ui_log_out)
                                            Spacer(Modifier.width(12.dp))
                                            Text(stringResource(R.string.logout))
                                        }
                                    }
                                }
                            }
                            SettingsPage.DEVICES -> {
                                if (!isAccount) {
                                    item {
                                        EmptySettings(R.string.sign_in_for_devices) { navigate(SettingsPage.SPACES) }
                                    }
                                } else {
                                    item {
                                        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                                            Text(
                                                shortProfileLabel(profile),
                                                modifier = Modifier.weight(1f),
                                                style = MaterialTheme.typography.titleMedium
                                            )
                                            MemoIconButton(
                                                R.drawable.ic_ui_refresh_cw,
                                                stringResource(R.string.refresh_devices),
                                                !model.devicesLoading && !model.devicesRefreshing && !model.revoking,
                                                onClick = model::loadDevices
                                            )
                                        }
                                    }
                                    model.forgetError?.let { error ->
                                        item { DevicesErrorRow(error, model::loadDevices) }
                                    }
                                    if (needsAuth) {
                                        // 凭据失效在设备区域内提供重新登录入口，云状态如实反映，保留本地笔记。
                                        item {
                                            Column(Modifier.fillMaxWidth().padding(vertical = 8.dp)) {
                                                Text(
                                                    stringResource(R.string.cloud_auth),
                                                    color = MaterialTheme.colorScheme.error
                                                )
                                                Button(
                                                    enabled = !model.busy,
                                                    onClick = { login(true) }
                                                ) { Text(stringResource(R.string.sign_in_again)) }
                                            }
                                        }
                                    } else {
                                        when {
                                            model.devicesLoading -> item { DevicesLoadingRow() }
                                            model.devicesError -> item {
                                                DevicesErrorRow(R.string.devices_load_failed, model::loadDevices)
                                            }
                                            else -> {
                                                if (model.devicesStale) {
                                                    item { DevicesStaleRow() }
                                                }
                                                if (model.revokeError) {
                                                    item {
                                                        DevicesErrorRow(R.string.revoke_failed, model::loadDevices)
                                                    }
                                                }
                                                model.devices.forEach { entry ->
                                                    item(key = "device-${entry.optString("id")}") {
                                                        DeviceEntryRow(
                                                            entry,
                                                            model.revoking,
                                                            { deviceDetails = entry },
                                                            { revoke = entry },
                                                            {
                                                                forget = JSONObject(entry.toString())
                                                                    .put("confirm_profile", profileId)
                                                                    .put("confirm_session", model.deviceSession)
                                                            }
                                                        )
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            SettingsPage.BACKUP, SettingsPage.CREATE, SettingsPage.RESTORE -> item {
                                BackupActions(page, dataActions, navigate)
                            }
                            SettingsPage.STORAGE -> item { StorageActions(dataActions) }
                            SettingsPage.TRANSFER -> {
                                item {
                                    SettingsGroup(R.string.export_short) {
                                        SettingsRow(
                                            R.drawable.ic_ui_file_output,
                                            stringResource(
                                                if (model.trash) R.string.export_trash else R.string.export_space
                                            ),
                                            !model.busy && model.bootstrap == null,
                                            onClick = onExport
                                        )
                                    }
                                }
                                item { PreferenceFileActions() }
                                if (isAccount && model.bootstrap == null) {
                                    item {
                                        HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
                                        SectionTitle(R.string.copy_import)
                                        TextButton(
                                            onClick = { importSource = JSONObject().put("id", "local").put("kind", "local") },
                                            enabled = !model.busy
                                        ) {
                                            MemoIcon(R.drawable.ic_ui_copy)
                                            Spacer(Modifier.width(12.dp))
                                            Text(
                                                pluralStringResource(
                                                    R.plurals.import_count,
                                                    model.state.optInt("local_import_count"),
                                                    model.state.optInt("local_import_count")
                                                )
                                            )
                                        }
                                    }
                                    profiles.filter { it.optString("kind") == "recovery" }.forEach { recovery ->
                                        item(key = "recover-${recovery.optString("id")}") {
                                            TextButton(onClick = { importSource = recovery }, enabled = !model.busy) {
                                                MemoIcon(R.drawable.ic_ui_rotate_ccw)
                                                Spacer(Modifier.width(12.dp))
                                                Text(stringResource(R.string.copy_recovery, profileLabel(recovery)))
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    importSource?.let { source ->
        MemoAlertDialog(
            onDismissRequest = { importSource = null },
            title = { Text(stringResource(R.string.import_confirm_title)) },
            text = { Text(stringResource(R.string.import_confirm_body, profileLabel(source), profileLabel(profile))) },
            confirmButton = {
                TextButton(onClick = {
                    importSource = null
                    model.importLocal(source.getString("id"))
                }, enabled = !model.busy) { Text(stringResource(R.string.confirm_import)) }
            },
            dismissButton = {
                TextButton(
                    onClick = { importSource = null }
                ) { Text(stringResource(R.string.skip_import)) }
            }
        )
    }
    forget?.let { entry ->
        MemoAlertDialog(
            onDismissRequest = { forget = null },
            title = { Text(stringResource(R.string.forget_device)) },
            text = { Text(stringResource(R.string.forget_device_confirm)) },
            confirmButton = {
                TextButton(onClick = {
                    forget = null
                    if (profileId == entry.optString("confirm_profile") && model.deviceSession == entry.optLong("confirm_session")) {
                        model.forgetDevice(
                            entry.getString("id")
                        )
                    }
                }) { Text(stringResource(R.string.forget_device)) }
            },
            dismissButton = { TextButton(onClick = { forget = null }) { Text(stringResource(R.string.cancel)) } }
        )
    }
    revoke?.let { entry ->
        MemoAlertDialog(
            onDismissRequest = { revoke = null },
            title = { Text(stringResource(R.string.revoke_title)) },
            text = { Text(stringResource(R.string.revoke_body)) },
            confirmButton = {
                TextButton(onClick = {
                    revoke = null
                    model.revokeDevice(entry.getString("id"))
                }) { Text(stringResource(R.string.confirm_revoke)) }
            },
            dismissButton = { TextButton(onClick = { revoke = null }) { Text(stringResource(R.string.cancel)) } }
        )
    }
    deviceDetails?.let { entry ->
        MemoAlertDialog(
            onDismissRequest = { deviceDetails = null },
            title = { Text(entry.optString("name")) },
            text = { Text("${entry.optString("id")}\n${formattedTime(entry.optString("last_seen_at"))}") },
            confirmButton = { TextButton(onClick = { deviceDetails = null }) { Text(stringResource(R.string.done)) } }
        )
    }
    if (about) {
        MemoAlertDialog(
            onDismissRequest = { about = false },
            title = { Text(stringResource(R.string.app_name)) },
            text = {
                Text(
                    stringResource(R.string.about, stringResource(R.string.app_name), BuildConfig.VERSION_NAME)
                )
            },
            confirmButton = { TextButton(onClick = { about = false }) { Text(stringResource(R.string.done)) } }
        )
    }
}

@Composable
private fun AuthFields(
    draft: AuthDraft,
    register: Boolean,
    enabled: Boolean,
    reauth: Boolean,
    onDraft: (AuthDraft) -> Unit,
    onRegister: () -> Unit,
    onSubmit: () -> Unit
) {
    Column(verticalArrangement = Arrangement.spacedBy(16.dp)) {
        Text(
            stringResource(
                if (reauth) R.string.sign_in_again else if (register) R.string.register_title else R.string.login_title
            ),
            style = MaterialTheme.typography.titleMedium
        )
        OutlinedTextField(draft.server, {
            onDraft(draft.copy(server = it))
        }, label = {
            Text(
                stringResource(R.string.server_address)
            )
        }, enabled = enabled, readOnly = reauth, singleLine = true, modifier = Modifier.fillMaxWidth())
        OutlinedTextField(draft.username, {
            onDraft(draft.copy(username = it))
        }, label = {
            Text(
                stringResource(R.string.username)
            )
        }, enabled = enabled, readOnly = reauth, singleLine = true, modifier = Modifier.fillMaxWidth())
        OutlinedTextField(draft.password, {
            onDraft(draft.copy(password = it))
        }, label = {
            Text(stringResource(R.string.password))
        }, enabled = enabled, visualTransformation = PasswordVisualTransformation(), singleLine = true, modifier = Modifier.fillMaxWidth())
        if (register) {
            OutlinedTextField(draft.invite, {
                onDraft(draft.copy(invite = it))
            }, label = {
                Text(
                    stringResource(R.string.invite)
                )
            }, enabled = enabled, singleLine = true, modifier = Modifier.fillMaxWidth())
        }
        OutlinedTextField(draft.device, {
            onDraft(draft.copy(device = it))
        }, label = {
            Text(
                stringResource(R.string.device_name)
            )
        }, enabled = enabled, singleLine = true, modifier = Modifier.fillMaxWidth())
        Column(Modifier.fillMaxWidth()) {
            Button(
                onClick = onSubmit,
                modifier = Modifier.fillMaxWidth(),
                enabled = enabled && draft.server.isNotBlank() && draft.username.isNotBlank() &&
                    draft.password.isNotBlank() && (!register || draft.invite.isNotBlank())
            ) { Text(stringResource(if (register) R.string.register_sign_in else R.string.sign_in)) }
            if (!reauth) {
                TextButton(onClick = onRegister, enabled = enabled) {
                    Text(stringResource(if (register) R.string.existing_account else R.string.register_title))
                }
            }
        }
    }
}

@Composable
private fun SectionTitle(label: Int) {
    Text(
        stringResource(label),
        style = MaterialTheme.typography.labelLarge,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        modifier = Modifier.padding(vertical = 8.dp)
    )
}

@Composable
private fun ProfileRow(profile: JSONObject, selected: Boolean, enabled: Boolean, onClick: () -> Unit) {
    Row(
        Modifier.fillMaxWidth().heightIn(
            min = 56.dp
        ).selectable(
            selected = selected,
            enabled = enabled,
            role = Role.RadioButton,
            onClick = onClick
        ).padding(vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(16.dp)
    ) {
        MemoIcon(if (profile.optString("kind") == "local") R.drawable.ic_ui_file_text else R.drawable.ic_ui_cloud)
        Column(Modifier.weight(1f)) {
            val recovery = profile.optString("kind") == "recovery"
            Text(
                if (recovery) profileLabel(profile) else shortProfileLabel(profile),
                maxLines = if (recovery) 2 else 1,
                overflow = TextOverflow.Ellipsis
            )
            profile.nullableString("server_url")?.let {
                Text(
                    it,
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis
                )
            }
            if (profile.optBoolean(
                    "read_only"
                )
            ) {
                Text(stringResource(R.string.preserved_readonly), style = MaterialTheme.typography.bodySmall)
            }
        }
        if (selected) MemoIcon(R.drawable.ic_ui_check, tint = MaterialTheme.colorScheme.primary)
    }
}

@Composable
private fun EmptySettings(label: Int, onAccount: () -> Unit) {
    Column(Modifier.fillMaxWidth().padding(vertical = 32.dp), horizontalAlignment = Alignment.CenterHorizontally) {
        Text(stringResource(label), color = MaterialTheme.colorScheme.onSurfaceVariant)
        TextButton(onClick = onAccount) { Text(stringResource(R.string.tab_spaces)) }
    }
}

/** 设备区域无缓存加载提示；只作用于本区域，其他导航保持可用。 */
@Composable
private fun DevicesLoadingRow() {
    Row(
        Modifier.fillMaxWidth().padding(vertical = 16.dp),
        horizontalArrangement = Arrangement.Center,
        verticalAlignment = Alignment.CenterVertically
    ) {
        CircularProgressIndicator(Modifier.size(18.dp), strokeWidth = 2.dp)
        Spacer(Modifier.width(12.dp))
        Text(stringResource(R.string.devices_loading), color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

/** 设备区域行内脱敏错误与重试；不弹模态网络错误，不当作空设备列表。 */
@Composable
private fun DevicesErrorRow(label: Int, onRetry: () -> Unit) {
    Column(Modifier.fillMaxWidth().padding(vertical = 8.dp)) {
        Text(stringResource(label), color = MaterialTheme.colorScheme.error)
        TextButton(onClick = onRetry) { Text(stringResource(R.string.devices_retry)) }
    }
}

/** 已有缓存但刷新失败：保留旧数据并标记未刷新，不声称实时权威状态。 */
@Composable
private fun DevicesStaleRow() {
    Text(
        stringResource(R.string.devices_refresh_failed),
        style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        modifier = Modifier.fillMaxWidth().padding(vertical = 8.dp)
    )
}

/** 单条设备行：名称、最近在线时间与吊销入口；吊销请求局部互斥。 */
@Composable
private fun DeviceEntryRow(
    entry: JSONObject,
    revoking: Boolean,
    onDetails: () -> Unit,
    onRevoke: () -> Unit,
    onForget: () -> Unit
) {
    val name = entry.optString("name").ifEmpty { stringResource(R.string.device) } +
        if (entry.optBoolean("current")) stringResource(R.string.current_device) else ""
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Column(
            Modifier.weight(1f).clickable(onClick = onDetails).padding(vertical = 8.dp)
        ) {
            Text(name, style = MaterialTheme.typography.bodyLarge)
            Text(
                formattedTime(entry.optString("last_seen_at")),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant
            )
        }
        MemoIconButton(
            R.drawable.ic_ui_log_out,
            stringResource(
                if (entry.isNull("revoked_at")) R.string.revoke else R.string.revoked
            ),
            !revoking && entry.isNull("revoked_at")
        ) { onRevoke() }
        if (!entry.isNull("revoked_at") && entry.optBoolean("can_remove")) {
            MemoIconButton(
                R.drawable.ic_ui_trash_2,
                stringResource(R.string.forget_device),
                !revoking,
                onClick = onForget
            )
        }
    }
    HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
}
