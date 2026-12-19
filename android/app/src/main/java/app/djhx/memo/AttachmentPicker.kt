package app.djhx.memo

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.activity.result.contract.ActivityResultContract
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import org.json.JSONObject
import uniffi.djhx_memo_core.AttachmentInput
import java.io.File
import java.io.InputStream

internal data class ImageSelection(val start: Int, val end: Int)

internal const val MAX_PICKED_IMAGES = 9
internal const val MAX_IMAGE_INPUT_BYTES = 64L * 1024 * 1024

/**
 * Use AndroidX to choose the available picker, but keep every returned ClipData position.
 * Its default parser collects a set and drops missing URIs, which can silently shorten a batch.
 * Only an explicit cancellation may finish without an image or an error.
 */
internal class ImagePickerContract<I>(private val picker: ActivityResultContract<I, List<Uri>>) :
    ActivityResultContract<I, Result<ImageSource.Picked?>>() {
    override fun createIntent(context: Context, input: I): Intent = picker.createIntent(context, input)

    override fun parseResult(resultCode: Int, intent: Intent?): Result<ImageSource.Picked?> {
        if (resultCode == Activity.RESULT_CANCELED) return Result.success(null)
        return runMemoOperation {
            if (resultCode != Activity.RESULT_OK || intent == null) throw CoreFailure("ATTACHMENT_READ_FAILED", "")
            // A picker may mirror one clip entry in data. A separate URI would make the batch ambiguous.
            val clip = intent.clipData
            val single = intent.data
            val count = clip?.itemCount ?: 1
            if (count > MAX_PICKED_IMAGES) throw CoreFailure("ATTACHMENT_BATCH_LIMIT", "")
            if (count == 0) throw CoreFailure("ATTACHMENT_READ_FAILED", "")
            val uris = List(count) { index ->
                val uri = if (clip == null) single else clip.getItemAt(index).uri
                uri?.takeIf { it.scheme == "content" } ?: throw CoreFailure("ATTACHMENT_READ_FAILED", "")
            }
            if (single != null && single !in uris) throw CoreFailure("ATTACHMENT_READ_FAILED", "")
            ImageSource.Picked(uris)
        }
    }
}

internal class ImageSelectionSource(val takeInsertion: () -> ImageInsertion? = { null }) {
    var editor: android.widget.EditText? = null

    fun selection(text: String): ImageSelection? {
        val view = editor?.takeIf { it.isAttachedToWindow && it.text.toString() == text } ?: return null
        val start = view.selectionStart
        val end = view.selectionEnd
        if (start < 0 || end < 0) return null
        return ImageSelection(minOf(start, end), maxOf(start, end))
    }
}

/** Convert Android's UTF-16 selection to the Core's byte offsets without splitting a code point. */
internal fun imageByteOffset(text: String, offset: Int): Int? {
    if (offset !in 0..text.length) return null
    if (offset in 1 until text.length && text[offset - 1].isHighSurrogate() && text[offset].isLowSurrogate()) return null
    return text.substring(0, offset).toByteArray(Charsets.UTF_8).size
}

internal sealed interface ImageSource {
    class Picked(val uris: List<Uri>) : ImageSource {
        constructor(uri: Uri) : this(listOf(uri))
    }
    class Capture(val jpeg: ByteArray) : ImageSource
    class Received(val files: List<File>) : ImageSource
}

internal fun MemoModel.completeImage(token: String, uri: Uri?) = finishImage(token, uri?.let(ImageSource::Picked))

internal fun photoWaitMessage(busy: Boolean, updateLocked: Boolean): Int? = when {
    updateLocked -> R.string.camera_wait_update
    busy -> R.string.camera_wait_busy
    else -> null
}

/** A retake shares the editor token, so the button must identify the exact frame it displayed. */
internal fun ImageSource.Capture.canConfirm(reviewed: ImageSource.Capture?, waitMessage: Int?): Boolean =
    this === reviewed && waitMessage == null

/** A single native undo record for one core edit, anchored to the exact pre-commit source. */
internal class ImageInsertion(
    val before: String,
    val after: String,
    val range: ImageSelection,
    val initialize: Boolean = false
) {
    val cursor = after.length - (before.length - range.end)

    fun replacement(current: String, expected: String): String? {
        if (current != before || expected != after || cursor < range.start) return null
        if (!after.startsWith(before.substring(0, range.start)) || !after.endsWith(before.substring(range.end))) return null
        return after.substring(range.start, cursor)
    }
}

internal class ImageEdit(val revision: Long, val request: JSONObject, val range: ImageSelection) {
    val token: String get() = request.getString("request_id")

    // Keep the unconfirmed shot with its editor operation across rotation, never in a Bundle.
    var shot by mutableStateOf<ImageSource.Capture?>(null)

    fun matchesSavedNote(note: JSONObject?): Boolean = note?.optString("id") == request.nullableString("id") &&
        note?.optString("generation") == request.nullableString("expected_generation")
}

/** Stage granted content one file at a time before entering core. Each scope owns one stream and temp file. */
internal fun <T> withImageSources(context: Context, image: ImageSource, consume: (List<AttachmentInput>) -> T): T {
    if (image is ImageSource.Capture) return image.jpeg.inputStream().use { consume(listOf(FileImageInput(it))) }
    if (image is ImageSource.Received) {
        require(image.files.size in 1..MAX_PICKED_IMAGES)
        val captured = mutableListOf<AttachmentInput>()
        fun readAt(index: Int): T {
            if (index == image.files.size) return consume(captured)
            return image.files[index].inputStream().use { input ->
                captured.add(FileImageInput(input))
                readAt(index + 1)
            }
        }
        return readAt(0)
    }
    val uris = (image as ImageSource.Picked).uris
    if (uris.size !in 1..MAX_PICKED_IMAGES) throw CoreFailure("ATTACHMENT_BATCH_LIMIT", "")
    val inputs = mutableListOf<AttachmentInput>()
    fun stage(index: Int): T {
        if (index == uris.size) return consume(inputs)
        return withPickedImage(context, uris[index]) {
            inputs.add(it)
            stage(index + 1)
        }
    }
    return stage(0)
}

private fun <T> withPickedImage(context: Context, uri: Uri, consume: (AttachmentInput) -> T): T {
    if (uri.scheme != "content") throw CoreFailure("ATTACHMENT_READ_FAILED", "")
    val staged = File.createTempFile("memo-picked-image-", ".tmp", importStaging(context))
    try {
        val input = context.contentResolver.openInputStream(uri)
            ?: throw CoreFailure("ATTACHMENT_READ_FAILED", "")
        input.use { source -> staged.outputStream().use { copyBoundedImage(source, it) } }
        return staged.inputStream().use { consume(FileImageInput(it)) }
    } finally {
        staged.delete()
    }
}

private fun importStaging(context: Context): File {
    val directory = context.cacheDir.resolve("import")
    if (!directory.isDirectory && !directory.mkdir() && !directory.isDirectory) {
        throw java.io.IOException("Import staging unavailable")
    }
    return directory
}

private fun copyBoundedImage(source: InputStream, output: java.io.OutputStream) {
    val maximum = MAX_IMAGE_INPUT_BYTES
    val buffer = ByteArray(64 * 1024)
    var total = 0L
    while (true) {
        val count = source.read(buffer, 0, minOf(buffer.size.toLong(), maximum + 1 - total).toInt())
        if (count < 0) return
        if (count == 0) throw CoreFailure("ATTACHMENT_READ_FAILED", "")
        total += count
        if (total > maximum) throw CoreFailure("ATTACHMENT_INPUT_TOO_LARGE", "")
        output.write(buffer, 0, count)
    }
}

private class FileImageInput(private val source: InputStream) : AttachmentInput {
    override fun readChunk(maximum: UInt): ByteArray? {
        if (maximum == 0u || maximum > 64u * 1024u) return null
        return try {
            source.readNBytesCompat(maximum.toInt())
        } catch (_: java.io.IOException) {
            null
        }
    }
}

// InputStream.readNBytes is not available on all supported Android versions.
private fun InputStream.readNBytesCompat(maximum: Int): ByteArray {
    val bytes = ByteArray(maximum)
    val count = read(bytes)
    return when {
        count < 0 -> ByteArray(0)
        count == 0 -> throw java.io.IOException()
        count == maximum -> bytes
        else -> bytes.copyOf(count)
    }
}
