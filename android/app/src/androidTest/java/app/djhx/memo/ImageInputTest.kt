package app.djhx.memo

import android.content.ContentValues
import android.graphics.Bitmap
import android.net.Uri
import android.os.SystemClock
import android.provider.MediaStore
import android.view.View
import android.view.ViewGroup
import android.widget.EditText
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

    private fun jpeg(width: Int = 120): ImageSource.Capture {
        val bytes = ByteArrayOutputStream()
        val image = Bitmap.createBitmap(width, 80, Bitmap.Config.ARGB_8888)
        try {
            image.eraseColor(android.graphics.Color.BLUE)
            assertTrue(image.compress(Bitmap.CompressFormat.JPEG, 90, bytes))
            return ImageSource.Capture(bytes.toByteArray())
        } finally {
            image.recycle()
        }
    }

    private fun findEditor(view: View): EditText? {
        if (view is EditText && view.isShown) return view
        if (view is ViewGroup) {
            for (i in 0 until view.childCount) findEditor(view.getChildAt(i))?.let { return it }
        }
        return null
    }

    @Test
    fun pickedImagesCommitTogetherAndUndoOnce() {
        val app = InstrumentationRegistry.getInstrumentation().targetContext
        assumeTrue(app.packageName.endsWith(".validation014"))
        val resolver = app.contentResolver
        val created = mutableListOf<Uri>()
        fun source(bytes: ByteArray): Uri {
            val values = ContentValues().apply {
                put(MediaStore.Images.Media.DISPLAY_NAME, "batch-image-test.jpg")
                put(MediaStore.Images.Media.MIME_TYPE, "image/jpeg")
                put(MediaStore.Images.Media.IS_PENDING, 1)
            }
            val uri = checkNotNull(resolver.insert(MediaStore.Images.Media.EXTERNAL_CONTENT_URI, values))
            created.add(uri)
            checkNotNull(resolver.openOutputStream(uri)).use { it.write(bytes) }
            return uri
        }
        try {
            val first = source(jpeg().jpeg)
            val second = source(jpeg(width = 150).jpeg)
            val bad = source(byteArrayOf(1, 2, 3))
            val stale = source(jpeg().jpeg)
            assertEquals(1, resolver.delete(stale, null, null))
            created.remove(stale)
            ActivityScenario.launch(MainActivity::class.java).use { scenario ->
                lateinit var model: MemoModel
                scenario.onActivity { model = ViewModelProvider(it)[MemoModel::class.java] }
                await { model.state.optJSONObject("profile")?.optString("kind") == "local" && !model.busy }
                scenario.onActivity { model.newNote() }
                lateinit var input: EditText
                await {
                    var ready = false
                    scenario.onActivity { activity ->
                        findEditor(activity.window.decorView)?.let {
                            input = it
                            ready = input.isEnabled && model.canInsertImage && !model.busy
                        }
                    }
                    ready
                }
                val original = "前🙂替换后"
                scenario.onActivity { input.text.insert(0, original) }
                fun pick(uris: List<Uri>) {
                    scenario.onActivity {
                        input.setSelection(3, 5)
                        model.beginImage(ImageSelection(input.selectionStart, input.selectionEnd))
                    }
                    await { model.imageEdit != null && !model.busy }
                    scenario.onActivity {
                        model.finishImage(checkNotNull(model.imageEdit).token, ImageSource.Picked(uris))
                    }
                    await { model.imageEdit == null && !model.busy }
                }
                pick(List(MAX_PICKED_IMAGES + 1) { first })
                assertEquals(R.string.image_batch_limit, model.message?.resource)
                val previous = model.selected?.getString("generation")
                scenario.onActivity { model.dismissMessage() }
                pick(listOf(first, stale))
                assertEquals(R.string.image_read_failed, model.message?.resource)
                assertEquals(original, model.content)
                assertEquals(previous, model.selected?.getString("generation"))
                scenario.onActivity { model.dismissMessage() }
                pick(listOf(first, bad))
                assertNotNull(model.message)
                assertEquals(original, model.content)
                assertEquals(previous, model.selected?.getString("generation"))
                scenario.onActivity { model.dismissMessage() }
                pick(listOf(second, first, second))
                assertNull(model.message)
                val after = model.content
                assertEquals(
                    listOf("150", "120", "150"),
                    Regex("w=([0-9]+)").findAll(after).map { it.groupValues[1] }.toList()
                )
                assertEquals(after, model.selected?.getString("content"))
                await { input.text.toString() == after && input.isEnabled }
                scenario.onActivity {
                    assertEquals(after.length - 1, input.selectionStart)
                    assertTrue(input.onTextContextMenuItem(android.R.id.undo))
                    assertEquals(original, input.text.toString())
                    assertEquals(original, model.content)
                }
                await { model.selected?.getString("content") == original && !model.pending }
                scenario.onActivity { model.trashNotes(listOf(checkNotNull(model.selected))) }
                await { !model.busy }
            }
        } finally {
            created.forEach { resolver.delete(it, null, null) }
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
