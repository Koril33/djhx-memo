package app.djhx.memo

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp

/** A device-only transport choice; package trust and install state remain in Rust. */
@OptIn(ExperimentalLayoutApi::class)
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
    UpdateCard {
        Text(stringResource(R.string.update_source), style = MaterialTheme.typography.titleSmall)
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            for ((key, label) in listOf("memo" to "memo.djhx.site", "github" to "GitHub")) {
                FilterChip(
                    selected = state.optString("download_source", "memo") == key,
                    onClick = { updates.changeSource(key) },
                    enabled = canChooseSource,
                    label = { Text(label) }
                )
            }
            FilterChip(
                selected = state.optString("download_source") == "custom",
                onClick = { mirrorBase = state.optString("custom_base_url").takeUnless { it == "null" }.orEmpty() },
                enabled = canChooseSource,
                label = { Text(stringResource(R.string.update_mirror_base)) },
            )
        }
        Text(
            stringResource(if (sourcePending) R.string.update_source_wait else R.string.update_source_help),
            style = MaterialTheme.typography.bodySmall
        )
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
        for ((field, label) in listOf(
            "catalog_url" to R.string.update_catalog_url,
            "selected_package_url" to R.string.update_package_url,
            "observed_package_url" to R.string.update_observed_url,
            "cache_location" to R.string.update_cache_location,
        )) {
            state.nullableString(field)?.let {
                Text(stringResource(label, it), style = MaterialTheme.typography.bodySmall)
            }
        }
        Text(
            stringResource(
                if (state.optBoolean("catalog_verified")) {
                    R.string.update_catalog_verified
                } else {
                    R.string.update_catalog_unverified
                }
            ),
            style = MaterialTheme.typography.bodySmall
        )
        Text(
            stringResource(
                if (state.optBoolean("package_verified")) {
                    R.string.update_package_verified
                } else {
                    R.string.update_package_unverified
                }
            ),
            style = MaterialTheme.typography.bodySmall
        )
        TextButton(onClick = updates::openReleasePage) { Text(stringResource(R.string.update_release_page)) }
    }
}
