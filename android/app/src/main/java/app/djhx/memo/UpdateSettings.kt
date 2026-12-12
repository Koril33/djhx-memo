package app.djhx.memo

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch
import java.util.Locale

/** A foreground-only action. A completed transfer never opens the system installer on its own. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun UpdateNotice(model: MemoModel, settings: () -> Unit) {
    val updates = (LocalContext.current.applicationContext as MemoApplication).updates
    if (!updates.foreground) return
    val focus = LocalFocusManager.current
    val target = updates.ready
    val state = updates.status
    val version = state.optJSONObject("candidate")?.nullableString("version")
    val pending = updates.installing || updates.recoveryRequired
    val actionable = !updates.operationPending && !updates.preferencesPending &&
        version != null && version != state.nullableString("deferred") &&
        (target != null || state.optString("phase") == "available")
    if (!pending && !actionable && updates.installError == null) return
    FlowRow(Modifier.fillMaxWidth().padding(horizontal = 12.dp), horizontalArrangement = Arrangement.End) {
        if (pending || updates.installError != null) {
            TextButton(onClick = settings) { Text(stringResource(R.string.update_title)) }
        } else {
            TextButton(onClick = settings) {
                Text(stringResource(R.string.update_candidate_version, version.orEmpty()))
            }
            if (target != null) {
                FilledTonalButton(onClick = {
                    focus.clearFocus()
                    updates.startInstall(model, false, target)
                }, enabled = !model.busy) { Text(stringResource(R.string.update_install)) }
            }
        }
    }
}

/** Overview, release action and device preferences have distinct visual groups. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun UpdateSettings(model: MemoModel) {
    val updates = (LocalContext.current.applicationContext as MemoApplication).updates
    val state = updates.status
    val candidate = state.optJSONObject("candidate")
    val phase = when {
        state.optString("phase") == "ready" && updates.platformFailure != null -> "failed"
        state.optString("phase") == "ready" && updates.ready == null -> "verifying"
        else -> state.optString("phase")
    }
    val working = updates.operationPending || updates.installing || updates.preferencesPending || updates.recoveryRequired ||
        phase in setOf("checking", "downloading", "preparing", "verifying")
    val nativeError = state.nullableString("error")?.takeUnless { it == "UPDATE_CANCELED" }
    val error = updates.installError ?: updates.platformFailure ?: nativeError
    val information = error in setOf("UPDATE_INSTALL_CANCELED", "UPDATE_INSTALL_WAIT_CANCELED", "UPDATE_INSTALL_UNKNOWN")
    Column(verticalArrangement = Arrangement.spacedBy(16.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(16.dp)) {
            Surface(shape = RoundedCornerShape(14.dp), color = MaterialTheme.colorScheme.primaryContainer) {
                Box(Modifier.size(48.dp), contentAlignment = Alignment.Center) {
                    MemoIcon(R.drawable.ic_ui_download, tint = MaterialTheme.colorScheme.onPrimaryContainer)
                }
            }
            Column(Modifier.weight(1f)) {
                Text(stringResource(R.string.app_name), style = MaterialTheme.typography.titleMedium)
                Text(
                    "v${BuildConfig.VERSION_NAME} · ${stringResource(R.string.update_stable)}",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant
                )
            }
        }
        UpdateSourcePreference(updates, working)
        VerifiedUpdateExport(updates, model, !working)
        UpdateStatus(updates, error, phase)
        UpdateCard {
            if (candidate != null) {
                Text(
                    stringResource(R.string.update_candidate_version, candidate.optString("version")),
                    style = MaterialTheme.typography.titleSmall
                )
                Text(
                    mib(candidate.optLong("size")) + " MiB",
                    style = MaterialTheme.typography.labelMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant
                )
                Text(candidate.optString("notes"), style = MaterialTheme.typography.bodyMedium)
            } else {
                Text(
                    stringResource(if (phase == "up_to_date") R.string.update_current else R.string.update_maintain),
                    style = MaterialTheme.typography.titleSmall
                )
            }
            if (phase == "downloading" && candidate != null) {
                LinearProgressIndicator(
                    progress = { state.optLong("downloaded").toFloat() / candidate.optLong("size").coerceAtLeast(1) },
                    modifier = Modifier.fillMaxWidth()
                )
                Text(
                    "${mib(state.optLong("downloaded"))} / ${mib(candidate.optLong("size"))} MiB",
                    style = MaterialTheme.typography.labelMedium
                )
            }
            if (error != null) UpdateFailureNotice(error, information)
            if (state.optString("target") == "android-universal-apk" || updates.canCancelInstallation) {
                UpdateActions(model, updates, phase, working, candidate != null)
            } else {
                Text(stringResource(R.string.update_not_managed))
            }
        }
        if (state.optString("target") == "android-universal-apk") {
            UpdateCard {
                Text(stringResource(R.string.update_preferences), style = MaterialTheme.typography.titleSmall)
                val enabled = !updates.installing && !updates.preferencesPending && !updates.recoveryRequired
                DownloadPreference(updates, enabled)
            }
        }
    }
}

@Composable
private fun UpdateStatus(updates: AppUpdates, error: String?, phase: String) {
    val state = updates.status
    Surface(
        shape = RoundedCornerShape(24.dp),
        color = if (phase == "up_to_date") MaterialTheme.colorScheme.primaryContainer else MaterialTheme.colorScheme.surfaceVariant
    ) {
        Text(
            stringResource(
                when {
                    updates.recoveryRequired -> R.string.update_recovery_state
                    updates.waitingForSystemInstaller -> R.string.update_external_wait
                    error == "UPDATE_INSTALL_CANCELED" -> R.string.update_install_cancelled_state
                    error == "UPDATE_INSTALL_WAIT_CANCELED" -> R.string.update_wait_cancelled_state
                    state.optBoolean("cache_pending") -> R.string.update_pending_check
                    else -> updatePhase(phase)
                }
            ),
            Modifier.padding(horizontal = 12.dp, vertical = 6.dp),
            style = MaterialTheme.typography.labelMedium
        )
    }
    if (state.optLong("last_checked") > 0) {
        Text(
            stringResource(
                R.string.update_last_check,
                formattedTime(java.time.Instant.ofEpochSecond(state.optLong("last_checked")).toString())
            ),
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant
        )
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun UpdateActions(
    model: MemoModel,
    updates: AppUpdates,
    phase: String,
    working: Boolean,
    hasCandidate: Boolean
) {
    val approved = updates.ready
    val canDownload = updates.status.optBoolean("can_download")
    val focus = LocalFocusManager.current
    FlowRow(
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp)
    ) {
        if (phase == "downloading") {
            OutlinedButton(
                onClick = { updates.action("cancel") }
            ) { Text(stringResource(R.string.cancel)) }
        } else {
            Button(onClick = {
                when {
                    phase == "ready" -> {
                        focus.clearFocus()
                        updates.startInstall(model, false, approved)
                    }
                    canDownload -> updates.action("download")
                    else -> updates.action("check")
                }
            }, enabled = !model.busy && (!working || phase == "checking" && !updates.installing && !updates.preferencesPending)) {
                if (working) {
                    CircularProgressIndicator(
                        Modifier.size(16.dp),
                        strokeWidth = 2.dp
                    )
                    Spacer(Modifier.width(8.dp))
                }
                Text(
                    stringResource(
                        when {
                            phase == "ready" -> R.string.update_install
                            canDownload -> R.string.update_download
                            else -> R.string.update_check
                        }
                    )
                )
            }
        }
        if (hasCandidate && !working) {
            if (canDownload || phase == "ready") {
                TextButton(onClick = { updates.action("check") }) { Text(stringResource(R.string.update_check)) }
            }
            if (phase == "ready") {
                OutlinedButton(onClick = {
                    focus.clearFocus()
                    updates.startInstall(model, true, approved)
                }, enabled = !model.busy) { Text(stringResource(R.string.update_system_install)) }
            }
            if (phase == "available" || phase == "ready") {
                TextButton(onClick = { updates.action("defer") }) { Text(stringResource(R.string.update_later)) }
            }
        }
        PendingInstallationActions(updates)
    }
}

@Composable
private fun PendingInstallationActions(updates: AppUpdates) {
    if (updates.needsConfirmation) {
        Button(
            onClick = updates::continueInstallation
        ) { Text(stringResource(R.string.update_continue)) }
    }
    if (updates.canCancelInstallation) {
        TextButton(
            onClick = updates::cancelInstallation
        ) {
            Text(
                stringResource(
                    when { updates.recoveryRequired -> R.string.update_retry_recovery
                        updates.waitingForSystemInstaller -> R.string.update_cancel_wait
                        else -> R.string.cancel }
                )
            )
        }
    }
}

@Composable
private fun UpdateFailureNotice(error: String, information: Boolean) {
    val colors = MaterialTheme.colorScheme
    val background = if (information) colors.surfaceVariant else colors.errorContainer
    val content = if (information) colors.onSurfaceVariant else colors.onErrorContainer
    Surface(shape = RoundedCornerShape(10.dp), color = background) {
        Row(Modifier.padding(12.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            MemoIcon(R.drawable.ic_ui_circle_alert, tint = content)
            Text(stringResource(updateError(error)), style = MaterialTheme.typography.bodySmall, color = content)
        }
    }
}

@Composable
internal fun UpdateCard(content: @Composable ColumnScope.() -> Unit) {
    Surface(
        Modifier.fillMaxWidth(),
        shape = RoundedCornerShape(16.dp),
        border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
        color = MaterialTheme.colorScheme.surface
    ) {
        Column(Modifier.padding(20.dp), verticalArrangement = Arrangement.spacedBy(16.dp), content = content)
    }
}

@Composable
private fun DownloadPreference(updates: AppUpdates, enabled: Boolean) {
    var expanded by remember { mutableStateOf(false) }
    LaunchedEffect(enabled) { if (!enabled) expanded = false }
    val state = updates.status
    val policy = state.optString("download_policy", "unmetered")
    val mode = when {
        !state.optBoolean("auto_check", true) -> "manual"
        policy == "notify" -> "notify"
        else -> "auto"
    }
    val choices = listOf(
        "auto" to R.string.automatic_downloads,
        "notify" to R.string.update_notify,
        "manual" to R.string.update_manual
    )
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Text(stringResource(R.string.update_auto), Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium)
        Box {
            TextButton(onClick = { expanded = true }, enabled = enabled) {
                Text(stringResource(choices.first { it.first == mode }.second))
                Spacer(Modifier.width(4.dp))
                MemoIcon(R.drawable.ic_ui_chevron_down)
            }
            DropdownMenu(expanded = expanded, onDismissRequest = { expanded = false }) {
                choices.forEach { (value, text) ->
                    DropdownMenuItem(enabled = enabled, text = { Text(stringResource(text)) }, onClick = {
                        expanded = false
                        if (value != mode) updates.preferences(value != "manual", policyForMode(value, policy))
                    }, trailingIcon = { if (mode == value) MemoIcon(R.drawable.ic_ui_check) })
                }
            }
        }
    }
    if (mode == "auto") {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            Text(stringResource(R.string.update_any), Modifier.weight(1f))
            Switch(
                checked = policy == "any",
                enabled = enabled,
                onCheckedChange = { updates.preferences(true, if (it) "any" else "unmetered") }
            )
        }
        Text(
            stringResource(if (policy == "any") R.string.update_metered_warning else R.string.update_unmetered),
            style = MaterialTheme.typography.bodySmall
        )
    }
    val network = when (state.optString("network")) {
        "unmetered" -> R.string.update_unmetered_short
        "metered" -> R.string.update_network_metered
        "offline" -> R.string.update_network_offline
        else -> R.string.update_network_unknown
    }
    Text(stringResource(network), style = MaterialTheme.typography.bodySmall)
    if (updates.preferencesPending) Text(stringResource(R.string.update_saving))
}

internal fun policyForMode(mode: String, existing: String): String = when (mode) {
    "manual" -> existing
    "notify" -> "notify"
    else -> "unmetered"
}

private fun mib(bytes: Long) = String.format(Locale.ROOT, "%.1f", bytes / 1048576.0)
private fun updatePhase(phase: String): Int = when (phase) {
    "checking", "verifying" -> R.string.update_checking
    "available" -> R.string.update_available
    "downloading" -> R.string.update_downloading
    "ready" -> R.string.update_ready
    "up_to_date" -> R.string.update_current
    "completed" -> R.string.update_completed
    "failed" -> R.string.update_failed
    "canceled" -> R.string.update_cancelled
    "preparing" -> R.string.update_preparing
    else -> R.string.update_idle
}

internal fun updateError(code: String): Int = when (code) {
    "UPDATE_BROWSER" -> R.string.update_browser_failed
    "UPDATE_INSTALL_RECOVERY" -> R.string.update_install_recovery
    "UPDATE_INSTALL_BLOCKED" -> R.string.update_install_blocked
    "UPDATE_INSTALL_CONFLICT" -> R.string.update_install_conflict
    "UPDATE_INSTALL_INVALID" -> R.string.update_install_invalid
    "UPDATE_INSTALL_INCOMPATIBLE" -> R.string.update_incompatible
    "UPDATE_INSTALL_STORAGE" -> R.string.update_install_storage
    "UPDATE_INSTALL_CANCELED" -> R.string.update_install_cancelled
    "UPDATE_INSTALL_WAIT_CANCELED" -> R.string.update_wait_cancelled
    "UPDATE_INSTALL_UNKNOWN" -> R.string.update_install_unknown
    "UPDATE_INSTALL_TIMEOUT" -> R.string.update_install_timeout
    "UPDATE_INSTALL_BACKGROUND" -> R.string.update_install_background
    "UPDATE_INSTALL_UNAVAILABLE" -> R.string.update_install_unavailable
    "UPDATE_BUSY" -> R.string.preferences_busy
    "UPDATE_CHANGED" -> R.string.update_changed
    "UPDATE_NETWORK" -> R.string.update_network
    "UPDATE_SIGNATURE", "UPDATE_PACKAGE", "UPDATE_CATALOG", "UPDATE_REPLAY" -> R.string.update_invalid
    "UPDATE_EXPIRED" -> R.string.update_expired
    "UPDATE_INCOMPATIBLE", "UPDATE_UNSUPPORTED" -> R.string.update_incompatible
    "UPDATE_SAVE" -> R.string.update_save
    "UPDATE_STORAGE" -> R.string.update_storage
    else -> R.string.update_failed
}

@Composable
private fun VerifiedUpdateExport(updates: AppUpdates, model: MemoModel, enabled: Boolean) {
    val exportScope = rememberCoroutineScope()
    val exportPackage = rememberLauncherForActivityResult(
        ActivityResultContracts.CreateDocument("application/vnd.android.package-archive"),
    ) { uri ->
        if (uri != null) {
            exportScope.launch {
                try {
                    updates.saveVerifiedPackage(uri)
                    model.reportText(R.string.update_package_exported)
                } catch (error: kotlinx.coroutines.CancellationException) {
                    throw error
                } catch (_: Exception) {
                    model.reportText(R.string.update_package_export_failed)
                }
            }
        }
    }
    if (updates.ready == null) return
    TextButton(onClick = { exportPackage.launch("djhx-memo-update.apk") }, enabled = enabled) {
        Text(stringResource(R.string.update_package_export))
    }
}
