package app.djhx.memo

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.pdf.PdfRenderer
import android.os.ParcelFileDescriptor
import android.os.SystemClock
import androidx.lifecycle.ViewModelProvider
import androidx.test.core.app.ActivityScenario
import androidx.test.platform.app.InstrumentationRegistry
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import java.io.File
import java.util.UUID
import java.util.zip.ZipFile

/** A local-only JNI round trip, including repeated occurrences of a staged, already validated image. */
class ShareRoundTripTest {
    private fun localImage(folder: File): File {
        val picture = File(folder, "fixture.png")
        val bitmap = Bitmap.createBitmap(93, 128, Bitmap.Config.ARGB_8888)
        try {
            bitmap.eraseColor(android.graphics.Color.GREEN)
            picture.outputStream().use { check(bitmap.compress(Bitmap.CompressFormat.PNG, 100, it)) }
        } finally {
            bitmap.recycle()
        }
        return picture
    }

    @Test
    fun nineImagesAndCaptionCommitOnceAndAllReadingCopiesOpen() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        assumeTrue(context.packageName.endsWith(".validation014"))
        val folder = File(context.cacheDir, UUID.randomUUID().toString()).apply { check(mkdir()) }
        try {
            ActivityScenario.launch(MainActivity::class.java).use { scenario ->
                lateinit var model: MemoModel
                scenario.onActivity { model = ViewModelProvider(it)[MemoModel::class.java] }
                val end = SystemClock.elapsedRealtime() + 30_000
                while ((!model.acceptsIncoming() || model.busy) && SystemClock.elapsedRealtime() < end) {
                    SystemClock.sleep(80)
                }
                assertEquals("local", model.state.getJSONObject("profile").getString("kind"))
                val caption = "# 图片试验🙂\n\n| A | B |\n| --- | --- |\n| 甲 | 乙 |\n\n" +
                    "Mixed text 中文 sample\n\n".repeat(86)
                val picture = localImage(folder)
                val incoming = IncomingShare(caption, List(9) { picture }, emptyList())
                val revision = model.state.getJSONObject("attachments").getString("selection_revision")
                val target = IncomingTarget(
                    model.currentProfileId(),
                    revision,
                    IncomingMode.NEW,
                    model.document,
                    "",
                    ImageSelection(0, 0),
                    null,
                    null
                )
                runBlocking {
                    val result = model.gateway.insertShare(incoming, target, revision)
                    val source = result.getString("content")
                    assertTrue(source.startsWith(caption.trimEnd()))
                    assertEquals(9, source.split("djhx:attachment/sha256/").size - 1)
                    val snapshot = NoteCopySnapshot(
                        source,
                        target.profile,
                        result.getString("id"),
                        result.getString("generation"),
                        ImageClip.epoch
                    )
                    verifyCopies(context, folder, snapshot)
                }
            }
        } finally {
            folder.deleteRecursively()
        }
    }

    private suspend fun verifyCopies(context: Context, folder: File, snapshot: NoteCopySnapshot) {
        suspend fun generate(kind: NoteCopyKind) = generateCopy(context, folder, snapshot, kind, true, "")
        assertEquals(snapshot.source, generate(NoteCopyKind.MD).single().readText())
        assertTrue(generate(NoteCopyKind.TXT).single().readText().contains("中文 sample"))
        ZipFile(generate(NoteCopyKind.ZIP).single()).use { zip ->
            val entries = zip.entries().asSequence().filter { !it.isDirectory }.toList()
            assertEquals(1, entries.count { it.name.endsWith(".md") })
            val image = entries.single { it.name.startsWith("attachments/") }
            val bitmap = requireNotNull(zip.getInputStream(image).use { BitmapFactory.decodeStream(it) })
            bitmap.recycle()
        }
        val images = generate(NoteCopyKind.PNG)
        assertTrue(images.size > 1)
        images.forEachIndexed { index, image ->
            assertEquals("note-" + (index + 1).toString().padStart(3, '0') + ".png", image.name)
            val bitmap = requireNotNull(BitmapFactory.decodeFile(image.path))
            assertEquals(1190, bitmap.width)
            bitmap.recycle()
        }
        val pdf = generate(NoteCopyKind.PDF).single()
        if (InstrumentationRegistry.getArguments().getString("retainSyntheticPdf") == "1") {
            // The host extracts this isolated synthetic fixture for independent text and page checks.
            pdf.copyTo(File(context.cacheDir, "reading-copy-fixture.pdf"), overwrite = true)
        }
        PdfRenderer(ParcelFileDescriptor.open(pdf, ParcelFileDescriptor.MODE_READ_ONLY)).use { renderer ->
            assertTrue(renderer.pageCount > 1)
            for (index in 0 until renderer.pageCount) renderer.openPage(index).use { assertEquals(595, it.width) }
        }
    }
}
