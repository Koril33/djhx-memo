package app.djhx.memo

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext
import java.io.File
import java.nio.file.Files
import java.nio.file.LinkOption.NOFOLLOW_LINKS
import java.util.UUID

private const val PHOTO_PREFIX = "memo-camera-"
private val processPrefix = "${PHOTO_PREFIX}${UUID.randomUUID()}-"
private val shotDirectory = Regex("${PHOTO_PREFIX}[a-f0-9]{8}(-[a-f0-9]{4}){3}-[a-f0-9]{12}-.+")

// Unbinding may deliver an error while a JPEG job is still running. Queue cleanup
// behind CameraX's writer even when the preview coroutine has already been canceled.
internal val photoIo = Dispatchers.IO.limitedParallelism(1)

// CameraX writes its intermediate JPEG next to the destination. Only clear the
// direct children of a private shot directory, never following a directory link.
private fun clearPhotoDirectory(directory: File) {
    if (!Files.isDirectory(directory.toPath(), NOFOLLOW_LINKS)) return
    directory.listFiles()?.forEach { it.delete() }
    directory.delete()
}

/** Startup cleanup may run concurrently with the first capture of the new process. */
internal fun cleanInterruptedPhotos(cache: File) {
    cache.listFiles()?.forEach {
        if (shotDirectory.matches(it.name) && !it.name.startsWith(processPrefix)) clearPhotoDirectory(it)
    }
}

/** The writer waits for the CameraX callback and uses photoIo for JPEG processing. */
internal suspend fun stagedPhoto(cache: File, write: suspend (File) -> Unit): ImageSource.Capture =
    withContext(Dispatchers.IO) {
        val directory = Files.createTempDirectory(cache.toPath(), processPrefix).toFile()
        try {
            val jpeg = directory.resolve("photo.jpg")
            write(jpeg)
            ensureActive()
            check(Files.isRegularFile(jpeg.toPath(), NOFOLLOW_LINKS) && jpeg.length() in 1..MAX_IMAGE_INPUT_BYTES)
            ImageSource.Capture(jpeg.readBytes())
        } finally {
            withContext(NonCancellable + photoIo) { clearPhotoDirectory(directory) }
        }
    }
