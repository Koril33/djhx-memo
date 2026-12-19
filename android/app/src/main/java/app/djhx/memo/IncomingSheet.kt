package app.djhx.memo

import androidx.compose.foundation.Image
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import org.json.JSONObject

@Composable
internal fun IncomingSheet(model: MemoModel, selection: ImageSelectionSource, done: () -> Unit) {
    val inbox = model.inbox
    val item = inbox.ready
    val error = inbox.error
    when {
        inbox.additional && !inbox.submitting -> MemoAlertDialog(
            onDismissRequest = { inbox.chooseNext(false) },
            title = { Text(stringResource(R.string.incoming_another)) },
            text = { Text(stringResource(R.string.incoming_another_help)) },
            confirmButton = {
                TextButton(
                    onClick = { inbox.chooseNext(false) }
                ) { Text(stringResource(R.string.incoming_continue)) }
            },
            dismissButton = {
                TextButton(
                    onClick = { inbox.chooseNext(true) }
                ) { Text(stringResource(R.string.incoming_discard)) }
            }
        )
        inbox.loading || error != null -> MemoAlertDialog(
            onDismissRequest = { inbox.discard() },
            title = { Text(stringResource(R.string.incoming_title)) },
            text = { Text(stringResource(error ?: R.string.incoming_reading)) },
            confirmButton = { TextButton(onClick = { inbox.discard() }) { Text(stringResource(R.string.cancel)) } }
        )
        item != null && model.leaveImages == null -> key(item.id) {
            ChooseDestination(model, item, selection, done)
        }
    }
}

@Composable
private fun ChooseDestination(
    model: MemoModel,
    item: IncomingShare,
    selection: ImageSelectionSource,
    done: () -> Unit
) {
    val inbox = model.inbox
    val owner = model.state.optJSONObject("profile")
    val profile = owner?.optString("id").orEmpty()
    val revision = model.state.optJSONObject("attachments")?.nullableString("selection_revision")
    val writable = model.acceptsIncoming()
    val enabled = writable && !model.busy && !model.updateLocked && !model.composingText
    val hasEditor = model.editorOpen && model.selected?.optBoolean("deleted") != true
    val initial = remember(profile, model.document) {
        if (hasEditor) selection.selection(model.content) else null
    }
    var mode by remember(profile, model.document) {
        mutableStateOf(if (initial != null) IncomingMode.CURSOR else IncomingMode.NEW)
    }
    var target by remember(profile, model.document) { mutableStateOf<JSONObject?>(null) }
    val available = enabled && (mode != IncomingMode.APPEND || target != null) && profile.isNotEmpty()
    val destination = when (mode) {
        IncomingMode.CURSOR -> IncomingTarget(
            profile,
            revision,
            mode,
            model.document,
            model.content,
            initial ?: ImageSelection(0, 0),
            model.selected?.nullableString("id"),
            model.selected?.nullableString("generation")
        )
        IncomingMode.NEW -> IncomingTarget(
            profile,
            revision,
            mode,
            model.document,
            "",
            ImageSelection(0, 0),
            null,
            null
        )
        IncomingMode.APPEND -> {
            val body = target?.optString("content").orEmpty()
            IncomingTarget(
                profile,
                revision,
                mode,
                model.document,
                body,
                ImageSelection(body.length, body.length),
                target?.nullableString("id"),
                target?.nullableString("generation")
            )
        }
    }
    MemoAlertDialog(
        onDismissRequest = { if (!inbox.submitting) inbox.discard() },
        title = { Text(stringResource(R.string.incoming_title)) },
        text = {
            Column(
                Modifier.fillMaxWidth().verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(6.dp)
            ) {
                SharePreview(item)
                SpacePicker(model, owner)
                if (writable) {
                    val choices = mutableListOf(IncomingMode.NEW to stringResource(R.string.incoming_new))
                    if (initial != null) {
                        val where = if (initial.start == initial.end) R.string.incoming_insert else R.string.incoming_replace
                        val name = model.selected?.nullableString("title") ?: stringResource(R.string.incoming_new_note)
                        choices.add(IncomingMode.CURSOR to (stringResource(where) + " · " + name))
                    }
                    choices.add(IncomingMode.APPEND to stringResource(R.string.incoming_append))
                    choices.forEach { (key, label) ->
                        DestinationOption(label, mode == key, enabled) { mode = key }
                    }
                    if (mode == IncomingMode.APPEND) {
                        ExistingPicker(model, profile, target, enabled) { target = it }
                    }
                    if (mode != IncomingMode.NEW && owner?.optString("kind") == "account") {
                        Text(stringResource(R.string.incoming_public), style = MaterialTheme.typography.bodySmall)
                    }
                } else {
                    Text(stringResource(R.string.incoming_locked))
                }
                if (inbox.submitting) LinearProgressIndicator(Modifier.fillMaxWidth())
            }
        },
        confirmButton = {
            Button(enabled = available, onClick = { model.commitIncoming(item, destination, selection, done) }) {
                Text(stringResource(R.string.incoming_confirm))
            }
        },
        dismissButton = {
            TextButton(
                onClick = { inbox.discard() },
                enabled = !inbox.submitting
            ) { Text(stringResource(R.string.cancel)) }
        }
    )
}

@Composable
private fun SharePreview(item: IncomingShare) {
    if (item.caption.isNotBlank()) {
        Text(item.caption, Modifier.heightIn(max = 128.dp).verticalScroll(rememberScrollState()))
    }
    if (item.images.isNotEmpty()) {
        Text(stringResource(R.string.incoming_images, item.images.size))
        Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(4.dp)) {
            item.thumbnails.forEach { Image(it.asImageBitmap(), null, Modifier.size(64.dp)) }
        }
    }
}

@Composable
private fun SpacePicker(model: MemoModel, profile: JSONObject?) {
    var open by remember { mutableStateOf(false) }
    Box {
        TextButton(enabled = !model.busy && !model.updateLocked, onClick = { open = true }) {
            Text(profileLabel(profile))
            Icon(androidx.compose.ui.res.painterResource(R.drawable.ic_ui_chevron_down), null, Modifier.size(16.dp))
        }
        DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            model.state.optJSONArray("profiles")?.objects()?.filter { !it.optBoolean("read_only") }?.forEach {
                DropdownMenuItem(
                    text = { Text(profileLabel(it)) },
                    onClick = {
                        open = false
                        if (profile?.optString("id") != it.optString("id")) model.switchProfile(it.getString("id"))
                    }
                )
            }
        }
    }
}

@Composable
private fun DestinationOption(label: String, chosen: Boolean, enabled: Boolean, select: () -> Unit) {
    TextButton(enabled = enabled, onClick = select, modifier = Modifier.fillMaxWidth()) {
        RadioButton(selected = chosen, onClick = null, enabled = enabled)
        Spacer(Modifier.width(10.dp))
        Text(
            label,
            Modifier.weight(1f),
            maxLines = 2,
            overflow = TextOverflow.Ellipsis,
            color = MaterialTheme.colorScheme.onSurface
        )
    }
}

@Composable
private fun ExistingPicker(
    model: MemoModel,
    profile: String,
    selected: JSONObject?,
    enabled: Boolean,
    onSelect: (JSONObject?) -> Unit
) {
    var term by remember { mutableStateOf("") }
    var notes by remember { mutableStateOf(emptyList<JSONObject>()) }
    var choosing by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    LaunchedEffect(term, profile) {
        delay(150)
        runMemoOperation { model.incomingNotes(profile, term) }
            .onSuccess {
                notes = it.filterNot { row -> model.editorOpen && row.optString("id") == model.selected?.optString("id") }
            }
            .onFailure { model.inbox.error = R.string.incoming_failed }
    }
    OutlinedTextField(
        value = term,
        onValueChange = {
            term = it
            onSelect(null)
            notes = emptyList()
        },
        label = { Text(stringResource(R.string.incoming_search)) },
        enabled = enabled && !choosing,
        singleLine = true
    )
    Column(Modifier.fillMaxWidth().heightIn(max = 220.dp).verticalScroll(rememberScrollState())) {
        notes.take(50).forEach { note ->
            val id = note.getString("id")
            val label = note.nullableString("title") ?: stringResource(R.string.incoming_new_note)
            DestinationOption(label, selected?.optString("id") == id, enabled && !choosing) {
                choosing = true
                onSelect(null)
                scope.launch {
                    runMemoOperation { model.incomingNote(profile, id) }
                        .onSuccess { if (!it.optBoolean("deleted") && it.optString("id") == id) onSelect(it) }
                        .onFailure { model.inbox.error = R.string.incoming_failed }
                    choosing = false
                }
            }
        }
    }
}
