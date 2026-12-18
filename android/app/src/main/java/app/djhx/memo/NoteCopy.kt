package app.djhx.memo

import android.content.Context
import android.content.Intent
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.platform.LocalContext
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

internal data class LocalEditReceipt(val document: Long, val revision: Long, val id: String, val generation: String)

internal class NoteCopySnapshot(
    val source: String,
    val profile: String,
    val id: String?,
    val generation: String?,
    val epoch: Any,
    val pendingRevision: Long? = null
) {
    fun matches(document: Long, latest: LocalEditReceipt?, noteId: String?, version: String?): Boolean {
        if (id == noteId && generation == version) return true
        return pendingRevision != null && latest != null && latest.document == document &&
            latest.revision == pendingRevision && (id == null || id == noteId) &&
            latest.id == noteId && latest.generation == version && !version.isNullOrBlank()
    }
}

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
        snapshot.profile == model.currentProfileId() && snapshot.source == model.content &&
        snapshot.matches(document, model.committedEdit, model.selected?.optString("id"), model.selected?.optString("generation")) &&
        (snapshot.pendingRevision == null || snapshot.pendingRevision == model.editorRevision) &&
        model.state.optJSONObject("profile")?.optBoolean("read_only") == false &&
        model.selected?.optBoolean("deleted") != true

internal data class CopyPreferences(
    val kind: NoteCopyKind = NoteCopyKind.TXT,
    val appearance: CopyAppearance = CopyAppearance.AUTO,
    val date: Boolean = false,
    val brand: Boolean = false
) {
    fun dark(followDark: Boolean) = when (appearance) {
        CopyAppearance.AUTO -> followDark
        CopyAppearance.LIGHT -> false
        CopyAppearance.DARK -> true
    }

    fun footer(): String = if (kind != NoteCopyKind.PNG) {
        ""
    } else {
        listOfNotNull(
            if (brand) "DJHX MEMO" else null,
            if (date) java.time.LocalDate.now().toString() else null
        ).joinToString(" · ")
    }
}

internal enum class CopyAppearance { AUTO, LIGHT, DARK }

@Composable
// Storage providers and encoders can throw vendor-specific exceptions.
@Suppress("TooGenericExceptionCaught")
internal fun CopyChooser(model: MemoModel, binding: ShareBinding?, onClose: () -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val snapshot = remember {
        NoteCopySnapshot(
            model.content,
            model.state.getJSONObject("profile").getString("id"),
            model.selected?.optString("id"),
            model.selected?.optString("generation"),
            ImageClip.epoch,
            model.editorRevision.takeIf { model.pending }
        )
    }
    var options by remember { mutableStateOf(CopyPreferences()) }
    var busy by remember { mutableStateOf(false) }
    var failed by remember { mutableStateOf(false) }
    var saving by remember { mutableStateOf<File?>(null) }
    val followDark by rememberUpdatedState(MaterialTheme.colorScheme.background.luminance() < 0.45f)
    val document = remember { model.document }
    val alive = { isSnapshotCurrent(snapshot, model, document) }
    val picker = savePicker(saving, snapshot.epoch, alive, onClose, { failed = true }) {
        saving?.parentFile?.deleteRecursively()
        saving = null
        busy = false
    }
    DisposableEffect(Unit) {
        onDispose { saving?.parentFile?.deleteRecursively() }
    }

    fun act(save: Boolean) {
        if (busy) return
        busy = true
        failed = false
        // The button may retain a function reference across recompositions. Read live
        // state here and freeze exactly one request before any suspension or rendering.
        val chosen = options
        val dark = chosen.dark(followDark)
        val footer = chosen.footer()
        scope.launch {
            var temp: File? = null
            var handed = false
            try {
                check(alive())
                val folder = NoteCopies.folder(context)
                temp = folder
                val current = NoteCopySnapshot(
                    snapshot.source,
                    snapshot.profile,
                    model.selected?.optString("id"),
                    model.selected?.optString("generation"),
                    snapshot.epoch
                )
                val files = generateCopy(context, folder, current, chosen.kind, dark, footer)
                ensureActive()
                check(alive())
                if (save) {
                    val file = bundleImages(files)
                    ensureActive()
                    check(alive())
                    saving = file
                    picker.launch(
                        Intent(Intent.ACTION_CREATE_DOCUMENT).apply {
                            addCategory(Intent.CATEGORY_OPENABLE)
                            type = if (files.size > 1) NoteCopyKind.ZIP.mime else chosen.kind.mime
                            putExtra(Intent.EXTRA_TITLE, file.name)
                        }
                    )
                } else {
                    if (chosen.kind == NoteCopyKind.TXT && files.first().length() <= 65536L) {
                        val text = files.first().readText()
                        val send = Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, text)
                        context.startActivity(Intent.createChooser(send, null))
                    } else {
                        NoteCopies.send(context, files, chosen.kind.mime)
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
                if (saving == null) {
                    if (!handed) temp?.deleteRecursively()
                    busy = false
                }
            }
        }
    }
    NoteShareSheet(
        model, binding, snapshot.source.contains("!["), options, busy, failed, alive(),
        onChange = {
            options = it
            failed = false
        }, act = ::act, onClose = onClose
    )
}
