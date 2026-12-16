package app.djhx.memo

import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.asExecutor
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File
import java.io.IOException
import java.io.RandomAccessFile
import java.util.UUID
import kotlin.coroutines.Continuation
import kotlin.coroutines.resume
import kotlin.coroutines.suspendCoroutine

class PhotoStagingTest {
    @get:Rule val cache = TemporaryFolder()

    @Test fun preservesEncodedBytesButClearsCameraFilesAndInterruptedCaptures() = runBlocking {
        val interrupted = cache.newFolder("memo-camera-${UUID.randomUUID()}-123")
        interrupted.resolve("CameraX-aborted.jpg").writeBytes(byteArrayOf(2))
        val unrelated = cache.newFolder("memo-camera-archive").resolve("keep.jpg")
        unrelated.writeBytes(byteArrayOf(7))
        val payload = byteArrayOf(1, 2, 3)
        val result = stagedPhoto(cache.root) { file ->
            file.writeBytes(payload)
            file.resolveSibling("CameraX-working.jpg").writeBytes(byteArrayOf(4))
            cleanInterruptedPhotos(cache.root)
            assertFalse(interrupted.exists())
            assertTrue(file.exists())
        }
        assertArrayEquals(payload, result.jpeg)
        assertArrayEquals(byteArrayOf(7), unrelated.readBytes())
        assertEquals(listOf(unrelated.parentFile), cache.root.listFiles()?.toList())
    }

    @Test fun failedAndOversizedCapturesAreRemoved() = runBlocking {
        val failed = runCatching {
            stagedPhoto(cache.root) { file ->
                file.resolveSibling("CameraX-partial.jpg").writeBytes(byteArrayOf(4))
                throw IOException()
            }
        }
        assertTrue(failed.exceptionOrNull() is IOException)
        val oversized = runCatching {
            stagedPhoto(cache.root) { file ->
                RandomAccessFile(file, "rw").use { it.setLength(MAX_IMAGE_INPUT_BYTES + 1) }
            }
        }
        assertTrue(oversized.isFailure)
        assertTrue(cache.root.listFiles().orEmpty().isEmpty())
    }

    @Test fun earlyErrorQueuesCleanupBehindTheCameraWriter() = runBlocking {
        val written = CompletableDeferred<Boolean>()
        val failed = runCatching {
            stagedPhoto(cache.root) { file ->
                photoIo.asExecutor().execute {
                    val partial = file.resolveSibling("CameraX-pending.jpg")
                    written.complete(runCatching { partial.writeBytes(byteArrayOf(1)) }.isSuccess)
                }
                throw IOException()
            }
        }
        assertTrue(failed.exceptionOrNull() is IOException)
        assertTrue(written.isCompleted)
        assertTrue(written.await())
        assertTrue(cache.root.listFiles().orEmpty().isEmpty())
    }

    @Test fun cancellationWaitsForLateWriterAndDiscardsTheShot() = runBlocking {
        val writer = CompletableDeferred<Pair<File, Continuation<Unit>>>()
        val shot = launch {
            stagedPhoto(cache.root) { file ->
                suspendCoroutine<Unit> { writer.complete(file to it) }
            }
            fail("Canceled photo returned to the editor")
        }
        val (file, callback) = writer.await()
        shot.cancel()
        try {
            file.writeBytes(byteArrayOf(5))
        } finally {
            callback.resume(Unit)
        }
        shot.join()
        assertFalse(file.parentFile!!.exists())
    }
}
