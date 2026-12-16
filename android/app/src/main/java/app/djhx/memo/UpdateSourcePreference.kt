package app.djhx.memo

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp

/** A device-only transport choice; package trust and install state remain in Rust. */
@Composable
internal fun UpdateSourcePreference(updates: AppUpdates, working: Boolean) {
    val state = updates.status
    val phase = state.optString("phase")
    val installationBlocked = updates.installing || updates.recoveryRequired
    val sourcePending = updates.preferencesPending || state.optBoolean("source_changing")
    val commandBlocked = working && phase != "downloading"
    val canChooseSource = !(installationBlocked || sourcePending || commandBlocked)
    var mirrorBase by remember { mutableStateOf<String?>(null) }
    mirrorBase?.let { url ->
        AlertDialog(
            onDismissRequest = { mirrorBase = null },
            title = { Text(stringResource(R.string.update_mirror_base)) },
            text = {
                OutlinedTextField(
                    value = url,
                    onValueChange = { if (it.length <= 2048) mirrorBase = it },
                    singleLine = true,
                    placeholder = { Text("https://mirror.example/releases/") },
                )
            },
            confirmButton = {
                TextButton(
                    enabled = canChooseSource && url.isNotBlank(),
                    onClick = {
                        updates.changeSource("custom", url.trim())
                        mirrorBase = null
                    },
                ) { Text(stringResource(R.string.update_mirror_save)) }
            },
            dismissButton = {
                TextButton(onClick = { mirrorBase = null }) { Text(stringResource(R.string.cancel)) }
            },
        )
    }
    SettingsChoice(
        R.drawable.ic_ui_globe,
        R.string.update_source,
        state.optString("download_source", "memo"),
        listOf(
            "memo" to "memo.djhx.site",
            "github" to "GitHub",
            "custom" to stringResource(R.string.update_mirror_base)
        ),
        canChooseSource
    ) { selected ->
        if (selected == "custom") {
            mirrorBase = state.nullableString("custom_base_url").orEmpty()
        } else if (selected != state.optString("download_source")) {
            updates.changeSource(selected)
        }
    }
    Column(Modifier.padding(horizontal = 16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        if (sourcePending || phase == "failed") {
            Text(
                stringResource(if (sourcePending) R.string.update_source_wait else R.string.update_source_help),
                style = MaterialTheme.typography.bodySmall
            )
        }
        if (state.nullableString("source_error") != null) {
            Text(stringResource(R.string.update_source_failed), color = MaterialTheme.colorScheme.error)
        }
        if (phase == "ready") {
            state.nullableString("downloaded_from")?.let {
                val label = when (it) {
                    "memo" -> "memo.djhx.site"
                    "github" -> "GitHub"
                    else -> state.nullableString("custom_base_url").orEmpty()
                }
                Text(stringResource(R.string.update_source_received, label), style = MaterialTheme.typography.bodySmall)
            }
        }
    }
}

@Composable
internal fun UpdateDetails(updates: AppUpdates) {
    val state = updates.status
    var expanded by remember { mutableStateOf(false) }
    SettingsGroup(R.string.settings_update_more) {
        SettingsRow(
            R.drawable.ic_ui_shield_check,
            stringResource(R.string.settings_updates_info),
            expanded = expanded
        ) {
            expanded = !expanded
        }
        if (expanded) {
            SelectionContainer {
                Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                    for ((field, label) in listOf(
                        "catalog_url" to R.string.update_catalog_url,
                        "selected_package_url" to R.string.update_package_url,
                        "observed_package_url" to R.string.update_observed_url,
                        "cache_location" to R.string.update_cache_location
                    )) {
                        state.nullableString(field)?.let {
                            Text(stringResource(label, it), style = MaterialTheme.typography.bodySmall)
                        }
                    }
                    val catalog = if (state.optBoolean("catalog_verified")) {
                        R.string.update_catalog_verified
                    } else {
                        R.string.update_catalog_unverified
                    }
                    Text(stringResource(catalog), style = MaterialTheme.typography.bodySmall)
                    val packageStatus = packageVerificationLabel(
                        state.optString("phase"),
                        state.optBoolean("cache_pending"),
                        updates.ready != null,
                        updates.platformFailure != null || state.nullableString("error") == "UPDATE_PACKAGE"
                    )
                    Text(stringResource(packageStatus), style = MaterialTheme.typography.bodySmall)
                }
            }
        }
        SettingsDivider()
        SettingsRow(
            R.drawable.ic_ui_file_text,
            stringResource(R.string.update_release_page),
            onClick = updates::openReleasePage
        )
    }
}

/** “不可安装”也可能是没有取包或尚待在线核验，不能直接解释为验证失败。 */
internal fun packageVerificationLabel(phase: String, pending: Boolean, ready: Boolean, failed: Boolean): Int = when {
    failed -> R.string.update_package_unverified
    ready -> R.string.update_package_verified
    pending || phase in setOf("ready", "verifying", "downloading", "preparing") -> R.string.settings_pending_package
    phase in setOf("up_to_date", "idle", "available") -> R.string.settings_no_package
    else -> R.string.update_package_unverified
}
