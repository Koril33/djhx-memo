package app.djhx.memo

import android.graphics.Bitmap
import android.os.SystemClock
import androidx.lifecycle.ViewModelProvider
import androidx.test.core.app.ActivityScenario
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.Assert.*
import org.junit.Assume.assumeTrue
import org.junit.Test
import java.io.ByteArrayOutputStream

/** Exercises the real UI owner, JNI image pipeline and SQLite with a synthetic photo in an isolated application. */
class ImageInputTest {
    private fun await(check: () -> Boolean) {
        val end = SystemClock.elapsedRealtime() + 30000
        while (!check() && SystemClock.elapsedRealtime() < end) SystemClock.sleep(50)
        assertTrue("Image operation did not settle", check())
    }

    private fun jpeg(): ImageSource.Capture {
        val bytes = ByteArrayOutputStream()
        val image = Bitmap.createBitmap(120, 80, Bitmap.Config.ARGB_8888)
        try {
            image.eraseColor(android.graphics.Color.BLUE)
            assertTrue(image.compress(Bitmap.CompressFormat.JPEG, 90, bytes))
            return ImageSource.Capture(bytes.toByteArray())
        } finally {
            image.recycle()
        }
    }

    @Test
    fun cancelledAndStalePhotosCannotReplaceAnotherSelection() {
        val app = InstrumentationRegistry.getInstrumentation().targetContext
        assumeTrue(app.packageName.endsWith(".validation014"))
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            lateinit var model: MemoModel
            scenario.onActivity { model = ViewModelProvider(it)[MemoModel::class.java] }
            await { model.state.optJSONObject("profile")?.optString("kind") == "local" && !model.busy }
            scenario.onActivity { model.newNote() }
            await { model.canInsertImage && !model.busy }
            val text = "前🙂替换后"
            val photo = jpeg()
            scenario.onActivity { model.edit(text) }
            fun prepare(): ImageEdit {
                scenario.onActivity { model.beginImage(ImageSelection(3, 5)) }
                await { model.imageEdit != null && !model.busy }
                return checkNotNull(model.imageEdit)
            }
            val cancelled = prepare()
            scenario.onActivity {
                cancelled.shot = photo
                model.completeImage(cancelled.token, null)
                assertNull(cancelled.shot)
                assertEquals(text, model.content)
            }
            val stale = prepare()
            scenario.onActivity {
                model.edit(text + "!")
                stale.shot = photo
                model.finishImage(stale.token, photo)
                assertNull(stale.shot)
            }
            await { !model.busy }
            assertEquals(text + "!", model.content)
            val current = prepare()
            scenario.onActivity {
                model.completeImage(cancelled.token, null)
                assertSame(current, model.imageEdit)
                current.shot = photo
                model.finishImage(current.token, ImageSource.Capture(photo.jpeg.copyOf()))
                assertSame(photo, current.shot)
                // The local sync action yields to JNI. A queued click must not consume the preview.
                model.sync()
                assertTrue(model.busy)
                model.finishImage(current.token, photo)
                assertSame(current, model.imageEdit)
                assertSame(photo, current.shot)
            }
            await { !model.busy }
            assertEquals(text + "!", model.content)
            assertSame(photo, current.shot)
            scenario.recreate()
            scenario.onActivity {
                assertSame(current, ViewModelProvider(it)[MemoModel::class.java].imageEdit)
                model.finishImage(current.token, photo)
                model.finishImage(current.token, photo)
                assertNull(current.shot)
            }
            await { !model.busy && model.imageEdit == null }
            val content = model.content
            assertTrue(content.startsWith("前🙂\n\n![](djhx:attachment/sha256/"))
            assertTrue(content.endsWith("?h=80&w=120)\n\n后!"))
            assertEquals(1, "djhx:attachment".toRegex().findAll(content).count())
            assertEquals(content, model.selected?.getString("content"))
            scenario.onActivity { model.trashNotes(listOf(checkNotNull(model.selected))) }
            await { !model.busy }
        }
    }
}
