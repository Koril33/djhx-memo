package app.djhx.memo

import android.content.Context
import android.content.Intent
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.Checkbox
import androidx.compose.material3.FilterChip
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject
import java.io.File
import java.util.zip.ZipEntry
import java.util.zip.ZipFile
import java.util.zip.ZipOutputStream

internal enum class NoteCopyKind(val mime: String) {
    TXT("text/plain"), MD("text/markdown"), ZIP("application/zip"), PNG("image/png"), PDF("application/pdf")
}

internal class NoteCopySnapshot(
    val source: String,
    val profile: String,
    val id: String?,
    val generation: String?,
    val epoch: Any
)

private suspend fun snapshotArchive(context: Context, snapshot: NoteCopySnapshot, file: File): Boolean {
    val gateway = (context.applicationContext as MemoApplication).gateway
    val request = gateway.obj("attachment_editor_anchor", "profile_id" to snapshot.profile)
        .put("profile_id", snapshot.profile).put("content", snapshot.source)
        .put("id", snapshot.id ?: JSONObject.NULL)
        .put("expected_generation", snapshot.generation ?: JSONObject.NULL).put("text_only", false)
    val result = gateway.prepareImageExport(request)
    val job = checkNotNull(result.job)
    try {
        if (!result.zip) return false
        streamCopy(snapshot, job, file)
        return true
    } finally {
        job.destroy()
    }
}

private suspend fun streamCopy(snapshot: NoteCopySnapshot, job: uniffi.djhx_memo_core.LocalExportJob, file: File) {
    file.outputStream().buffered().use { output ->
        while (true) {
            kotlin.coroutines.coroutineContext.ensureActive()
            check(snapshot.epoch === ImageClip.epoch)
            val chunk = job.readChunk()
            if (chunk.isEmpty()) break
            output.write(chunk)
        }
    }
}

internal suspend fun generateCopy(
    context: Context,
    folder: File,
    snapshot: NoteCopySnapshot,
    kind: NoteCopyKind,
    dark: Boolean,
    footer: String
): List<File> = withContext(Dispatchers.IO) {
    check(folder.usableSpace > 16 * 1024 * 1024)
    val source = snapshot.source
    if (kind == NoteCopyKind.MD) return@withContext listOf(File(folder, "note.md").apply { writeText(source) })
    val rows = readingParts(source, context.getString(R.string.note_copy_image))
    if (kind == NoteCopyKind.TXT) {
        return@withContext listOf(File(folder, "note.txt").apply { writeText(rows.joinToString("\n") { it.text }) })
    }
    val archive = File(folder, "note.zip")
    val zipped = source.contains("![") && snapshotArchive(context, snapshot, archive)
    if (kind == NoteCopyKind.ZIP) {
        check(zipped)
        return@withContext listOf(archive)
    }
    try {
        val parts = if (footer.isEmpty()) rows else rows + ReadingPart(footer)
        (if (zipped) ZipFile(archive) else null).use {
            ReadingCopy(folder, kind == NoteCopyKind.PDF, dark).render(parts, it)
        }
    } finally {
        archive.delete()
    }
}

private suspend fun bundleImages(images: List<File>): File = withContext(Dispatchers.IO) {
    if (images.size == 1) return@withContext images.first()
    val file = File(images.first().parentFile, "images.zip")
    ZipOutputStream(file.outputStream().buffered()).use { zip ->
        for (image in images) {
            ensureActive()
            zip.putNextEntry(ZipEntry(image.name))
            image.inputStream().use { it.copyTo(zip) }
            zip.closeEntry()
        }
    }
    file
}

@Composable
// Storage providers can throw vendor-specific exceptions. Never expose their diagnostics.
@Suppress("TooGenericExceptionCaught")
private fun savePicker(
    saving: File?,
    epoch: Any,
    alive: () -> Boolean,
    onClose: () -> Unit,
    failed: () -> Unit,
    done: () -> Unit
): androidx.activity.result.ActivityResultLauncher<Intent> {
    val scope = rememberCoroutineScope()
    val context = LocalContext.current
    return rememberLauncherForActivityResult(
        ActivityResultContracts.StartActivityForResult()
    ) { result ->
        val uri = result.data?.data
        val target = saving
        if (result.resultCode != android.app.Activity.RESULT_OK || uri == null || target == null) {
            done()
        } else {
            scope.launch {
                var opened = false
                var complete = false
                try {
                    check(alive() && uri.scheme == "content")
                    withContext(Dispatchers.IO) {
                        checkNotNull(context.contentResolver.openOutputStream(uri, "wt")).use { output ->
                            opened = true
                            target.inputStream().use { input ->
                                val bytes = ByteArray(65536)
                                while (true) {
                                    ensureActive()
                                    check(epoch === ImageClip.epoch && alive())
                                    val n = input.read(bytes)
                                    if (n < 0) break
                                    output.write(bytes, 0, n)
                                }
                            }
                        }
                    }
                    check(alive())
                    complete = true
                    onClose()
                } catch (error: CancellationException) {
                    throw error
                } catch (_: Exception) {
                    failed()
                } finally {
                    // A picker result alone does not mean we created a file. Only remove a partial
                    // output after the provider accepted a stream, including on cancellation.
                    if (opened && !complete) {
                        withContext(NonCancellable + Dispatchers.IO) {
                            runCatching {
                                android.provider.DocumentsContract.deleteDocument(
                                    context.contentResolver,
                                    uri
                                )
                            }
                        }
                    }
                    done()
                }
            }
        }
    }
}

private fun isSnapshotCurrent(snapshot: NoteCopySnapshot, model: MemoModel, document: Long): Boolean =
    snapshot.epoch === ImageClip.epoch && model.editorOpen && document == model.document &&
        snapshot.profile == model.currentProfileId() && snapshot.id == model.selected?.optString("id") &&
        snapshot.generation == model.selected?.optString("generation") &&
        model.state.optJSONObject("profile")?.optBoolean("read_only") == false &&
        model.selected?.optBoolean("deleted") != true

@Composable
// Translate vendor picker and encoder exceptions to a single, non-sensitive error.
@Suppress("TooGenericExceptionCaught")
internal fun CopyChooser(model: MemoModel, onLink: (() -> Unit)?, onClose: () -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val snapshot = remember {
        NoteCopySnapshot(
            model.content,
            model.state.getJSONObject("profile").getString("id"),
            model.selected?.optString("id"),
            model.selected?.optString("generation"),
            ImageClip.epoch
        )
    }
    val hasImages = snapshot.source.contains("![")
    var kind by remember { mutableStateOf(NoteCopyKind.TXT) }
    var theme by remember { mutableStateOf(0) }
    var date by remember { mutableStateOf(false) }
    var brand by remember { mutableStateOf(false) }
    var busy by remember { mutableStateOf(false) }
    var failed by remember { mutableStateOf(false) }
    var files by remember { mutableStateOf(emptyList<File>()) }
    var saving by remember { mutableStateOf<File?>(null) }
    var handed by remember { mutableStateOf(false) }
    val dark = if (theme == 0) MaterialTheme.colorScheme.background.luminance() < 0.45f else theme == 2
    val document = remember { model.document }
    val alive = { isSnapshotCurrent(snapshot, model, document) }
    val picker = savePicker(saving, snapshot.epoch, alive, onClose, { failed = true }) {
        saving = null
        busy = false
    }
    DisposableEffect(Unit) {
        onDispose { if (!handed) files.firstOrNull()?.parentFile?.deleteRecursively() }
    }
    fun invalidate() {
        files.firstOrNull()?.parentFile?.deleteRecursively()
        files = emptyList()
        failed = false
    }
    fun act(save: Boolean) {
        if (busy) return
        busy = true
        failed = false
        scope.launch {
            try {
                check(alive())
                if (files.isEmpty()) {
                    val footer = listOfNotNull(
                        if (kind == NoteCopyKind.PNG && brand) "DJHX MEMO" else null,
                        if (kind == NoteCopyKind.PNG && date) java.time.LocalDate.now().toString() else null
                    ).joinToString(" · ")
                    val temp = NoteCopies.folder(context)
                    try {
                        files = generateCopy(context, temp, snapshot, kind, dark, footer)
                    } finally {
                        if (files.isEmpty()) temp.deleteRecursively()
                    }
                    check(alive())
                    if (files.size > 1) return@launch
                }
                check(alive())
                if (save) {
                    val file = bundleImages(files)
                    check(alive())
                    saving = file
                    picker.launch(
                        Intent(Intent.ACTION_CREATE_DOCUMENT).apply {
                            addCategory(Intent.CATEGORY_OPENABLE)
                            type = if (files.size > 1) NoteCopyKind.ZIP.mime else kind.mime
                            putExtra(Intent.EXTRA_TITLE, file.name)
                        }
                    )
                } else {
                    if (kind == NoteCopyKind.TXT && files.first().length() <= 65536L) {
                        val text = files.first().readText()
                        val send = Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, text)
                        context.startActivity(Intent.createChooser(send, null))
                    } else {
                        NoteCopies.send(context, files, kind.mime)
                        handed = true
                    }
                    onClose()
                }
            } catch (error: CancellationException) {
                throw error
            } catch (_: Exception) {
                saving = null
                failed = true
            } finally {
                if (saving == null) busy = false
            }
        }
    }
    CopyOptions(
        model.selected?.optString("title").orEmpty(), hasImages, kind, theme, date, brand,
        busy, failed, files.size, onLink, onClose, ::invalidate, ::act,
        { kind = it }, { theme = it }, { date = it }, { brand = it }
    )
}

@Composable
private fun CopyOptions(
    title: String,
    hasImages: Boolean,
    kind: NoteCopyKind,
    theme: Int,
    date: Boolean,
    brand: Boolean,
    busy: Boolean,
    failed: Boolean,
    count: Int,
    onLink: (() -> Unit)?,
    onClose: () -> Unit,
    invalidate: () -> Unit,
    act: (Boolean) -> Unit,
    select: (NoteCopyKind) -> Unit,
    setTheme: (Int) -> Unit,
    setDate: (Boolean) -> Unit,
    setBrand: (Boolean) -> Unit
) {
    LocalizedDialog(onDismissRequest = onClose) {
        Surface(shape = MaterialTheme.shapes.large, modifier = Modifier.fillMaxWidth()) {
            Column(
                Modifier.verticalScroll(rememberScrollState()).padding(20.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp)
            ) {
                Text(stringResource(R.string.share_note), style = MaterialTheme.typography.titleLarge)
                Text(title, maxLines = 1)
                if (onLink != null) {
                    OutlinedButton(onClick = onLink, enabled = !busy) { Text(stringResource(R.string.note_copy_link)) }
                }
                Text(stringResource(R.string.note_copy), style = MaterialTheme.typography.titleMedium)
                Text(stringResource(R.string.note_copy_info), style = MaterialTheme.typography.bodySmall)
                val kinds = NoteCopyKind.entries.filter { it != NoteCopyKind.ZIP || hasImages }
                for (group in kinds.chunked(3)) {
                    Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        for (option in group) {
                            FilterChip(
                                selected = option == kind,
                                enabled = !busy,
                                onClick = {
                                    invalidate()
                                    select(option)
                                },
                                label = { Text(option.name) }
                            )
                        }
                    }
                }
                if (kind == NoteCopyKind.MD && hasImages) Text(stringResource(R.string.note_copy_source))
                if (kind == NoteCopyKind.ZIP) Text(stringResource(R.string.note_copy_archive))
                if (kind == NoteCopyKind.PNG) {
                    Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                        listOf(R.string.note_copy_auto, R.string.note_copy_light, R.string.note_copy_dark)
                            .forEachIndexed { index, label ->
                                FilterChip(
                                    selected = theme == index,
                                    enabled = !busy,
                                    onClick = {
                                        invalidate()
                                        setTheme(index)
                                    },
                                    label = { Text(stringResource(label)) }
                                )
                            }
                    }
                    Row {
                        Checkbox(date, {
                            invalidate()
                            setDate(it)
                        }, enabled = !busy)
                        Text(stringResource(R.string.note_copy_date), Modifier.padding(top = 12.dp))
                        Checkbox(brand, {
                            invalidate()
                            setBrand(it)
                        }, enabled = !busy)
                        Text(stringResource(R.string.note_copy_brand), Modifier.padding(top = 12.dp))
                    }
                }
                if (busy) LinearProgressIndicator(Modifier.fillMaxWidth())
                if (failed) Text(stringResource(R.string.note_copy_error), color = MaterialTheme.colorScheme.error)
                if (count > 1) Text(stringResource(R.string.note_copy_many, count))
                Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                    TextButton(onClick = onClose) { Text(stringResource(R.string.cancel)) }
                    OutlinedButton(
                        enabled = !busy,
                        onClick = { act(true) }
                    ) { Text(stringResource(R.string.note_copy_save)) }
                    Button(enabled = !busy, onClick = { act(false) }) { Text(stringResource(R.string.note_copy_send)) }
                }
            }
        }
    }
}
