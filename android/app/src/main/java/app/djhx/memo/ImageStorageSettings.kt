package app.djhx.memo

import androidx.compose.foundation.layout.*
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.CancellationException
import org.json.JSONObject

internal fun displayImageMB(n: Long): String = String.format(java.util.Locale.getDefault(), "%.1f MB", n / 1_000_000.0)

internal data class ImageUsagePanel(val usage: JSONObject?, val loading: Boolean, val refresh: () -> Unit)

// Hoist network work above the lazy list: scrolling is not a refresh gesture.
@Composable
internal fun rememberImageUsagePanel(model: MemoModel, profileId: String, local: Boolean): ImageUsagePanel {
    var revision by remember(profileId) { mutableIntStateOf(0) }
    var usage by remember(profileId) { mutableStateOf<JSONObject?>(null) }
    var loading by remember(profileId) { mutableStateOf(true) }
    LaunchedEffect(profileId, revision) {
        loading = true
        usage = try { model.imageUsage(profileId, local) } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (_: Exception) { null }
        loading = false
    }
    return ImageUsagePanel(usage, loading) { revision++ }
}

@Composable
internal fun ImageStorageSettings(panel: ImageUsagePanel) {
    var expanded by remember { mutableStateOf(false) }
    val usage = panel.usage
    val cloud = usage?.optJSONObject("cloud")
    val local = usage?.optLong("local_bytes", -1)?.takeIf { it >= 0 }
    val pending = usage?.has("pending_bytes") == true
    val used = cloud?.optLong("stored_bytes", -1) ?: -1
    val quota = cloud?.optLong("quota_bytes") ?: 0
    val queued = usage?.optLong("pending_bytes", -1) ?: -1
    val limit = usage?.optLong("pending_limit_bytes") ?: 0
    val summary = when {
        panel.loading -> "…"
        expanded -> null
        local != null -> displayImageMB(local)
        !needsAttention(used, quota) -> {
            stringResource(R.string.settings_image_amount, amount(used, quota), displayImageMB(quota))
        }
        else -> null
    }
    SettingsRow(
        R.drawable.ic_ui_hard_drive,
        stringResource(R.string.image_storage),
        value = summary,
        expanded = expanded
    ) {
        expanded = !expanded
    }
    Column(Modifier.padding(horizontal = 16.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        if (!panel.loading) {
            when {
                local != null -> if (expanded) Text(stringResource(R.string.local_image_bytes, displayImageMB(local)))
                cloud == null -> Text(stringResource(R.string.cloud_usage_unknown))
                else -> {
                    if (expanded || needsAttention(used, quota)) SpaceRemaining(R.string.cloud_images, used, quota)
                    if (!cloud.optBoolean("uploads_enabled")) Text(stringResource(R.string.image_upload_paused))
                }
            }
            if (pending && (expanded || needsAttention(queued, limit))) {
                SpaceRemaining(R.string.pending_images_this_device, queued, limit)
            }
        }
        if (expanded) {
            TextButton(
                enabled = !panel.loading,
                onClick = panel.refresh
            ) { Text(stringResource(R.string.refresh_image_usage)) }
        }
    }
}

private fun needsAttention(used: Long, limit: Long) = used < 0 || limit <= 0 || used >= limit - limit / 5

private fun amount(used: Long, limit: Long) = displayImageMB(used).let {
    if (used < limit && it == displayImageMB(limit)) "< $it" else it
}

@Composable
private fun SpaceRemaining(label: Int, used: Long, limit: Long) {
    if (limit <= 0 || used < 0) {
        Text(stringResource(label) + ": —")
        return
    }
    val full = used >= limit
    val warning = !full && needsAttention(used, limit)
    val display = amount(used, limit)
    val scheme = androidx.compose.material3.MaterialTheme.colorScheme
    Text(stringResource(R.string.image_space_used, stringResource(label), display, displayImageMB(limit)))
    androidx.compose.material3.LinearProgressIndicator(
        progress = { if (full) 1f else (used.toDouble() / limit).toFloat() },
        color = if (full) scheme.error else if (warning) scheme.tertiary else scheme.primary
    )
    if (full || warning) {
        Text(stringResource(if (full) R.string.quota_full else R.string.quota_warning))
        var expanded by remember { mutableStateOf(false) }
        TextButton(onClick = { expanded = !expanded }) { Text(stringResource(R.string.space_policy)) }
        if (expanded) Text(stringResource(R.string.space_policy_text))
    }
}
