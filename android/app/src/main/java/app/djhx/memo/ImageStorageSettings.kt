package app.djhx.memo

import androidx.compose.foundation.layout.Column
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.*
import androidx.compose.ui.res.stringResource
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
    Column {
        Text(stringResource(R.string.image_storage))
        if (panel.loading) {
            Text("…")
        } else {
            val local = panel.usage
            val cloud = local?.optJSONObject("cloud")
            if (local?.has("local_bytes") == true) {
                Text(stringResource(R.string.local_image_bytes, displayImageMB(local.getLong("local_bytes"))))
            } else if (cloud != null) {
                SpaceRemaining(R.string.cloud_images, cloud.getLong("stored_bytes"), cloud.getLong("quota_bytes"))
                if (!cloud.getBoolean("uploads_enabled")) Text(stringResource(R.string.image_upload_paused))
            } else {
                Text(stringResource(R.string.cloud_usage_unknown))
            }
            if (local?.has("pending_bytes") == true) {
                SpaceRemaining(
                    R.string.pending_images_this_device,
                    local.getLong("pending_bytes"),
                    local.getLong("pending_limit_bytes")
                )
            }
        }
        TextButton(
            enabled = !panel.loading,
            onClick = panel.refresh
        ) { Text(stringResource(R.string.refresh_image_usage)) }
    }
}

@Composable
private fun SpaceRemaining(label: Int, used: Long, limit: Long) {
    if (limit <= 0 || used < 0) {
        Text(stringResource(label) + ": —")
        return
    }
    val full = used >= limit
    val warning = !full && used >= limit - limit / 5
    val display = displayImageMB(used).let { if (!full && it == displayImageMB(limit)) "< $it" else it }
    val scheme = androidx.compose.material3.MaterialTheme.colorScheme
    Text(stringResource(R.string.image_space_used, stringResource(label), display, displayImageMB(limit)))
    androidx.compose.material3.LinearProgressIndicator(
        progress = { if (full) 1f else (used.toDouble() / limit).toFloat() },
        color = if (full) scheme.error else if (warning) scheme.tertiary else scheme.outline
    )
    if (full || warning) {
        Text(stringResource(if (full) R.string.quota_full else R.string.quota_warning))
        var expanded by remember { mutableStateOf(false) }
        TextButton(onClick = { expanded = !expanded }) { Text(stringResource(R.string.space_policy)) }
        if (expanded) Text(stringResource(R.string.space_policy_text))
    }
}
