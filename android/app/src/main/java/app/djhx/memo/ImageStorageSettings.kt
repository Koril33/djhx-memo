package app.djhx.memo

import androidx.compose.foundation.layout.Column
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.*
import androidx.compose.ui.res.stringResource
import kotlinx.coroutines.CancellationException
import org.json.JSONObject

private fun displayBytes(n: Long): String = when {
    n < 1024 -> "$n B"
    n < 1048576 -> "${n / 1024} KiB"
    else -> "${(n / 1048576.0 * 10).toLong() / 10.0} MiB"
}

internal data class ImageUsagePanel(val usage: JSONObject?, val loading: Boolean, val refresh: () -> Unit)

// Hoist network work above the lazy list: scrolling is not a refresh gesture.
@Composable
internal fun rememberImageUsagePanel(model: MemoModel, profileId: String): ImageUsagePanel {
    var revision by remember(profileId) { mutableIntStateOf(0) }
    var usage by remember(profileId) { mutableStateOf<JSONObject?>(null) }
    var loading by remember(profileId) { mutableStateOf(true) }
    LaunchedEffect(profileId, revision) {
        loading = true
        usage = try { model.imageUsage(profileId) } catch (cancelled: CancellationException) {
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
        if (panel.loading) Text("…") else {
            val local = panel.usage
            val cloud = local?.optJSONObject("cloud")
            if (cloud != null) {
                SpaceRemaining(R.string.cloud_images, cloud.getLong("stored_bytes"), cloud.getLong("quota_bytes"))
                if (!cloud.getBoolean("uploads_enabled")) Text(stringResource(R.string.image_upload_paused))
            } else Text(stringResource(R.string.cloud_usage_unknown))
            if (local != null) SpaceRemaining(R.string.pending_images_this_device, local.getLong("pending_bytes"), local.getLong("pending_limit_bytes"))
        }
        TextButton(enabled = !panel.loading, onClick = panel.refresh) { Text(stringResource(R.string.refresh_image_usage)) }
    }
}

@Composable
private fun SpaceRemaining(label: Int, used: Long, limit: Long) {
    Text(stringResource(R.string.image_space_remaining, stringResource(label), displayBytes((limit - used).coerceAtLeast(0)), displayBytes(limit)))
}
