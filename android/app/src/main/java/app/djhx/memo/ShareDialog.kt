package app.djhx.memo

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.os.Build
import android.os.PersistableBundle
import androidx.compose.foundation.focusable
import androidx.compose.foundation.horizontalScroll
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
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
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

internal enum class ShareMode { PAUSED, CREATE, ACTIVE, ROTATE, REVOKE, PENDING }

internal fun shareMode(hasLink: Boolean, paused: Boolean, current: Boolean, confirmation: String?): ShareMode =
    when {
        hasLink && confirmation == "revoke" -> ShareMode.REVOKE
        paused -> ShareMode.PAUSED
        hasLink && current && confirmation == "rotate" -> ShareMode.ROTATE
        hasLink -> ShareMode.ACTIVE
        current -> ShareMode.CREATE
        else -> ShareMode.PENDING
    }

internal class ShareGateway(private val gateway: CoreBridge) {
    // Reopening the panel must observe a previous write before exposing its link.
    val gate = Mutex()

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
                "note_id" to noteId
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
internal fun SharePanel(model: MemoModel, target: ShareTarget, onClose: () -> Unit) {
    val scope = rememberCoroutineScope()
    val context = LocalContext.current
    var rows by remember(target) { mutableStateOf(emptyList<JSONObject>()) }
    var issuedHere by remember(target) { mutableStateOf<String?>(null) }
    var loading by remember(target) { mutableStateOf(true) }
    var error by remember(target) { mutableStateOf<Int?>(null) }
    var duration by remember(target) { mutableStateOf(604800) }
    var confirmation by remember(target) { mutableStateOf<String?>(null) }
    var confirmId by remember(target) { mutableStateOf<String?>(null) }
    val paused = model.state.optBoolean("share_manage_only")
    var copyFeedback by remember(target) { mutableStateOf<Pair<String, Int>?>(null) }
    val note = model.selected
    val current = target.noteId != null && note != null && target.noteId == note.optString("id") &&
        target.generation == note.optString("generation") && !note.optBoolean("deleted") &&
        model.content == note.optString("content") && !model.pending && !model.composingText
    androidx.activity.compose.BackHandler(enabled = confirmation != null) { confirmation = null }

    suspend fun refresh(row: JSONObject? = null, operation: String? = null) {
        loading = true
        rows = emptyList()
        copyFeedback = null
        confirmation = null
        error = null
        try {
            model.shareGateway.gate.withLock {
                if (target.binding != model.shareBinding()) return
                if (row != null && operation != null) model.shareGateway.write(target, row, operation, duration)
                val updated = model.shareGateway.read(target)
                if (target.binding == model.shareBinding()) {
                    rows = updated
                    if (operation == "create" || operation == "rotate") {
                        issuedHere = updated.singleOrNull()?.optJSONObject("share")?.optString("url")
                    }
                }
            }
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
            if (target.noteId == null) {
                Text(stringResource(R.string.share_manage), style = MaterialTheme.typography.titleLarge)
            }
            target.title?.takeIf { target.noteId == null }?.let {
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
            if (paused) Text(stringResource(R.string.note_copy_paused))
            val showOverview = !loading && error == null && target.noteId == null
            if (showOverview && rows.none { !it.isNull("share") }) {
                Text(stringResource(R.string.share_empty))
            }
            LazyColumn(
                Modifier.weight(1f, fill = false).heightIn(max = 460.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp)
            ) {
                items(rows, key = { it.getString("note_id") }) { row ->
                    val shared = row.optJSONObject("share")
                    if (target.noteId == null) {
                        val id = row.getString("note_id")
                        Text(model.notes.firstOrNull { it.optString("id") == id }?.optString("title") ?: id)
                    }
                    val id = row.getString("note_id")
                    val mode = shareMode(shared != null, paused, current, confirmation.takeIf { confirmId == id })
                    if (shared != null) {
                        val expires = formattedTime(shared.getString("expires_at")) + " · " + LocalDisplayZone.current.id
                        if (mode == ShareMode.ACTIVE && target.noteId != null) {
                            val url = shared.getString("url")
                            // Even a refresh resolving within one frame replaces the grant,
                            // so clear the previous selection and copy feedback on every receipt.
                            key(row) {
                                PublishedNoteLink(
                                    url = url,
                                    expires = stringResource(R.string.share_until, expires),
                                    canRotate = current,
                                    showImageDetails = model.content.contains("djhx:attachment/sha256/") && issuedHere != url,
                                    onRefresh = { if (!loading) scope.launch { refresh() } },
                                    onRotate = {
                                        duration = 604800
                                        confirmId = id
                                        confirmation = "rotate"
                                    },
                                    onRevoke = {
                                        confirmId = id
                                        confirmation = "revoke"
                                    }
                                )
                            }
                            return@items
                        }
                        if (mode == ShareMode.ACTIVE) {
                            Text(
                                stringResource(R.string.share_active),
                                style = MaterialTheme.typography.labelLarge,
                                color = MaterialTheme.colorScheme.primary
                            )
                        }
                        Text(
                            stringResource(R.string.share_until, expires),
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant
                        )
                        Spacer(Modifier.size(8.dp))
                    }
                    if (mode == ShareMode.ACTIVE && shared != null) {
                        val url = shared.getString("url")
                        Text(
                            url,
                            modifier = Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).focusable(),
                            style = MaterialTheme.typography.bodySmall,
                            maxLines = 1,
                            softWrap = false
                        )
                        Spacer(Modifier.size(8.dp))
                        Text(
                            stringResource(R.string.share_follow),
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant
                        )
                        Spacer(Modifier.size(12.dp))
                        Button(modifier = Modifier.fillMaxWidth(), onClick = {
                            val copied = copyShare(context, url)
                            copyFeedback = id to if (copied) R.string.share_copied else R.string.share_copy_failed
                        }) {
                            MemoIcon(R.drawable.ic_ui_copy, Modifier.size(ButtonDefaults.IconSize))
                            Spacer(Modifier.width(ButtonDefaults.IconSpacing))
                            Text(stringResource(R.string.share_copy))
                        }
                        copyFeedback?.takeIf { it.first == id }?.let { Text(stringResource(it.second)) }
                        HorizontalDivider()
                    }
                    if (mode == ShareMode.REVOKE) {
                        Text(stringResource(R.string.stop_share_confirm))
                        TextButton(onClick = { if (!loading) scope.launch { refresh(row, "revoke") } }) {
                            Text(stringResource(R.string.share_revoke), color = MaterialTheme.colorScheme.error)
                        }
                    } else if (shared != null && mode != ShareMode.ROTATE) {
                        TextButton(onClick = {
                            confirmId = id
                            confirmation = "revoke"
                        }) {
                            Text(stringResource(R.string.share_revoke), color = MaterialTheme.colorScheme.error)
                        }
                    }
                    if (mode == ShareMode.PENDING) Text(stringResource(R.string.share_pending))
                    if (mode == ShareMode.CREATE || mode == ShareMode.ROTATE) {
                        Text(stringResource(R.string.share_confirm))
                        if (mode == ShareMode.ROTATE) Text(stringResource(R.string.share_reset_confirm))
                        Text(stringResource(R.string.share_expires))
                        val days = listOf(1, 7, 30)
                        ShareSegments(
                            days.map {
                                if (it == 1) {
                                    stringResource(
                                        R.string.note_copy_day
                                    )
                                } else {
                                    stringResource(R.string.share_days, it)
                                }
                            },
                            days.indexOf(duration / 86400)
                        ) { duration = days[it] * 86400 }
                        Spacer(Modifier.size(12.dp))
                        val rotate = mode == ShareMode.ROTATE
                        Button(modifier = Modifier.fillMaxWidth(), onClick = {
                            if (!loading) scope.launch { refresh(row, if (rotate) "rotate" else "create") }
                        }) {
                            Text(stringResource(if (rotate) R.string.share_rotate else R.string.share_create))
                        }
                    }
                }
            }
            val inlineRefresh = target.noteId != null && !paused && confirmation == null &&
                rows.any { !it.isNull("share") }
            if (!inlineRefresh) {
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
                    if (error != null) {
                        TextButton(enabled = !loading, onClick = { scope.launch { refresh() } }) {
                            Text(stringResource(R.string.share_retry))
                        }
                    } else if (target.noteId != null && confirmation == null && !loading) {
                        TextButton(onClick = { scope.launch { refresh() } }) {
                            Text(stringResource(R.string.share_refresh))
                        }
                    }
                    if (confirmation != null) {
                        TextButton(
                            onClick = { confirmation = null }
                        ) { Text(stringResource(R.string.cancel)) }
                    } else if (target.noteId == null) {
                        TextButton(onClick = onClose) { Text(stringResource(R.string.close)) }
                    }
                }
            }
        }
    }
}

/** Whole URLs and explicit text selections share the same clipboard protection. */
internal fun copyShare(context: Context, text: String): Boolean = try {
    val clip = ClipData.newPlainText(context.getString(R.string.share_copy), text)
    if (Build.VERSION.SDK_INT >= 33) {
        clip.description.extras = PersistableBundle().apply {
            putBoolean(android.content.ClipDescription.EXTRA_IS_SENSITIVE, true)
        }
    }
    context.getSystemService(ClipboardManager::class.java).setPrimaryClip(clip)
    true
} catch (_: RuntimeException) {
    false
}
