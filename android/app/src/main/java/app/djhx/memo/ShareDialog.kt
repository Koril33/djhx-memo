package app.djhx.memo

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.os.Build
import android.os.PersistableBundle
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch
import org.json.JSONException
import org.json.JSONObject
import java.util.UUID

internal data class ShareBinding(val profile: String, val session: String)

internal data class ShareTarget(
    val binding: ShareBinding,
    val noteId: String? = null,
    val generation: String? = null,
    val title: String? = null
)

internal class ShareGateway(private val gateway: CoreBridge) {
    suspend fun read(target: ShareTarget): List<JSONObject> {
        val (profile, session) = target.binding
        val noteId = target.noteId ?: return gateway.obj(
            "share_list",
            "profile_id" to profile,
            "share_session" to session
        ).getJSONArray("shares").objects()
        return listOf(
            gateway.obj(
                "share_get",
                "profile_id" to profile,
                "share_session" to session,
                "note_id" to noteId,
                "expected_generation" to target.generation
            )
        )
    }

    suspend fun write(target: ShareTarget, row: JSONObject, operation: String, duration: Int) {
        gateway.obj(
            "share_write",
            "profile_id" to target.binding.profile,
            "share_session" to target.binding.session,
            "note_id" to row.getString("note_id"),
            "operation" to operation,
            "expected_version" to row.getString("version"),
            "request_id" to UUID.randomUUID().toString(),
            "expected_generation" to target.generation,
            "expected_note_rev" to row.getString("note_rev"),
            "expires_in" to duration
        )
    }
}

@Composable
@Suppress("CyclomaticComplexMethod", "LongMethod")
internal fun ShareDialog(model: MemoModel, target: ShareTarget, onClose: () -> Unit) {
    LocalizedDialog(onDismissRequest = onClose) { SharePanel(model, target, onClose) }
}

@Composable
@Suppress("CyclomaticComplexMethod", "LongMethod")
internal fun SharePanel(model: MemoModel, target: ShareTarget, onClose: () -> Unit) {
    val scope = rememberCoroutineScope()
    val context = LocalContext.current
    var rows by remember(target) { mutableStateOf(emptyList<JSONObject>()) }
    var loading by remember(target) { mutableStateOf(true) }
    var error by remember(target) { mutableStateOf<Int?>(null) }
    var duration by remember(target) { mutableStateOf(604800) }
    var confirmation by remember(target) { mutableStateOf<String?>(null) }
    var confirmId by remember(target) { mutableStateOf<String?>(null) }
    var copied by remember(target) { mutableStateOf(false) }

    suspend fun refresh(row: JSONObject? = null, operation: String? = null) {
        loading = true
        copied = false
        confirmation = null
        error = null
        try {
            if (row != null && operation != null) model.shareGateway.write(target, row, operation, duration)
            rows = model.shareGateway.read(target)
        } catch (failure: CoreFailure) {
            rows = emptyList()
            error = errorResource(failure.code)
        } catch (_: JSONException) {
            rows = emptyList()
            error = errorResource("SHARE_INVALID_RESPONSE")
        } finally {
            loading = false
        }
    }

    LaunchedEffect(target) { refresh() }
    Surface(shape = MaterialTheme.shapes.large, modifier = Modifier.fillMaxWidth()) {
        Column(Modifier.padding(20.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Text(
                stringResource(if (target.noteId == null) R.string.share_manage else R.string.share_note),
                style = MaterialTheme.typography.titleLarge
            )
            target.title?.let {
                Text(
                    it,
                    style = MaterialTheme.typography.titleMedium,
                    maxLines = 1,
                    overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis
                )
            }
            if (loading) androidx.compose.material3.LinearProgressIndicator(modifier = Modifier.fillMaxWidth())
            error?.let {
                Text(stringResource(it), color = MaterialTheme.colorScheme.error)
                Text(stringResource(R.string.share_unknown))
            }
            if (copied) Text(stringResource(R.string.share_copied))
            if (!loading && error == null && rows.none { !it.isNull("share") }) {
                Text(stringResource(R.string.share_empty))
            }
            LazyColumn(
                Modifier.heightIn(min = 180.dp, max = 360.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp)
            ) {
                items(rows, key = { it.getString("note_id") }) { row ->
                    val shared = row.optJSONObject("share")
                    if (target.noteId == null) {
                        val id = row.getString("note_id")
                        Text(model.notes.firstOrNull { it.optString("id") == id }?.optString("title") ?: id)
                    }
                    if (shared != null) {
                        Text(shared.getString("url"), style = MaterialTheme.typography.bodySmall)
                        Text(stringResource(R.string.share_until, formattedTime(shared.getString("expires_at"))))
                        Row {
                            Button(enabled = !loading, onClick = {
                                copyShare(context, shared.getString("url"))
                                copied = true
                            }) {
                                MemoIcon(R.drawable.ic_ui_copy, Modifier.size(ButtonDefaults.IconSize))
                                Spacer(Modifier.width(ButtonDefaults.IconSpacing))
                                Text(stringResource(R.string.share_copy))
                            }
                            TextButton(enabled = !loading, onClick = {
                                confirmId = row.getString("note_id")
                                confirmation = "revoke"
                            }) {
                                Text(stringResource(R.string.share_revoke), color = MaterialTheme.colorScheme.error)
                            }
                        }
                    }
                    if (confirmation == "revoke" && confirmId == row.getString("note_id")) {
                        Text(stringResource(R.string.stop_share_confirm))
                        TextButton(enabled = !loading, onClick = { scope.launch { refresh(row, "revoke") } }) {
                            Text(stringResource(R.string.share_revoke), color = MaterialTheme.colorScheme.error)
                        }
                    } else if (target.noteId != null) {
                        Text(stringResource(R.string.share_expires))
                        Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                            listOf(1, 7, 30).forEach { days ->
                                val seconds = days * 86400
                                FilterChip(
                                    selected = duration == seconds,
                                    enabled = !loading,
                                    onClick = { duration = seconds },
                                    label = { Text(stringResource(R.string.share_days, days)) }
                                )
                            }
                        }
                        val mode = confirmation
                        if (mode != null) {
                            Text(stringResource(R.string.share_confirm))
                            if (mode == "rotate") Text(stringResource(R.string.share_reset_confirm))
                            Button(
                                enabled = !loading,
                                onClick = { scope.launch { refresh(row, mode) } }
                            ) {
                                val label = if (mode == "rotate") R.string.share_rotate else R.string.share_create
                                Text(stringResource(label))
                            }
                        } else {
                            val action = if (shared == null) "create" else "rotate"
                            if (shared == null) {
                                Button(enabled = !loading, onClick = { confirmation = action }) {
                                    Text(stringResource(R.string.share_create))
                                }
                            } else {
                                TextButton(enabled = !loading, onClick = { confirmation = action }) {
                                    Text(stringResource(R.string.share_rotate))
                                }
                            }
                        }
                    }
                }
            }
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
                if (error != null) {
                    TextButton(enabled = !loading, onClick = { scope.launch { refresh() } }) {
                        Text(stringResource(R.string.share_retry))
                    }
                }
                if (confirmation != null) {
                    TextButton(
                        onClick = { confirmation = null }
                    ) { Text(stringResource(R.string.cancel)) }
                } else {
                    TextButton(onClick = onClose) { Text(stringResource(R.string.close)) }
                }
            }
        }
    }
}

private fun copyShare(context: Context, url: String) {
    val clip = ClipData.newPlainText(context.getString(R.string.share_copy), url)
    if (Build.VERSION.SDK_INT >= 33) {
        clip.description.extras = PersistableBundle().apply {
            putBoolean(android.content.ClipDescription.EXTRA_IS_SENSITIVE, true)
        }
    }
    context.getSystemService(ClipboardManager::class.java).setPrimaryClip(clip)
}
