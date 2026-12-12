package app.djhx.memo

import android.content.Context
import android.net.Uri
import org.json.JSONObject
import uniffi.djhx_memo_core.AttachmentInput
import java.io.File
import java.io.InputStream

internal data class ImageSelection(val start: Int, val end: Int)

internal class ImageSelectionSource {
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

internal data class ImageEdit(val revision: Long, val request: JSONObject) {
    val token: String get() = request.getString("request_id")

    fun matchesSavedNote(note: JSONObject?): Boolean = note?.optString("id") == request.nullableString("id") &&
        note?.optString("generation") == request.nullableString("expected_generation")
}

/** Only the system picker supplies an input URI; no author text reaches this reader. */
internal fun <T> withPickedImage(context: Context, uri: Uri, consume: (AttachmentInput) -> T): T {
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
    val maximum = 64L * 1024 * 1024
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
