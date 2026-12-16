package app.djhx.memo

import android.content.ContentValues
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Rect
import android.os.SystemClock
import android.provider.MediaStore
import android.view.InputDevice
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.accessibility.AccessibilityNodeInfo
import android.view.inputmethod.InputMethodManager
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import androidx.lifecycle.ViewModelProvider
import androidx.test.core.app.ActivityScenario
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.Assert.*
import org.junit.Assume.assumeTrue
import org.junit.Test

/** Runs only in a disposable profile. Every image except the missing digest goes through the real JNI importer. */
class ImageViewerSequenceTest {
    private val inst = InstrumentationRegistry.getInstrumentation()
    private val ui by lazy { inst.uiAutomation }
    private val app = inst.targetContext
    private val refs = Regex("djhx:attachment/sha256/[a-f0-9]{64}")

    private fun await(label: String, check: () -> Boolean) {
        val end = SystemClock.elapsedRealtime() + 15000
        while (!check()) {
            assertTrue("Timed out: $label", SystemClock.elapsedRealtime() < end)
            SystemClock.sleep(100)
        }
    }

    private fun node(label: String): AccessibilityNodeInfo? {
        fun visit(n: AccessibilityNodeInfo): AccessibilityNodeInfo? {
            if (n.text?.toString() == label || n.contentDescription?.toString() == label) return n
            return (0 until n.childCount).firstNotNullOfOrNull { n.getChild(it)?.let(::visit) }
        }
        return ui.rootInActiveWindow?.let(::visit)
    }

    private fun click(label: String) {
        await(label) { node(label) != null }
        var button = checkNotNull(node(label))
        while (!button.isClickable && button.parent != null) button = button.parent
        assertTrue(label, button.isEnabled && button.performAction(AccessibilityNodeInfo.ACTION_CLICK))
    }

    private fun insert(scenario: ActivityScenario<MainActivity>, model: MemoModel, color: Int, tall: Boolean = false): String {
        val resolver = app.contentResolver
        val input = ContentValues().apply {
            put(MediaStore.Images.Media.DISPLAY_NAME, "memo-sequence-test.png")
            put(MediaStore.Images.Media.MIME_TYPE, "image/png")
        }
        val uri = checkNotNull(resolver.insert(MediaStore.Images.Media.EXTERNAL_CONTENT_URI, input))
        val image = Bitmap.createBitmap(240, if (tall) 2048 else 80, Bitmap.Config.ARGB_8888)
        try {
            image.eraseColor(color)
            if (tall) {
                val canvas = Canvas(image)
                canvas.drawRect(0f, 0f, 240f, 200f, Paint().apply { this.color = Color.RED })
                canvas.drawRect(0f, 1848f, 240f, 2048f, Paint().apply { this.color = Color.BLUE })
            }
            checkNotNull(resolver.openOutputStream(uri)).use {
                assertTrue(image.compress(Bitmap.CompressFormat.PNG, 100, it))
            }
            val count = refs.findAll(model.content).count()
            scenario.onActivity {
                val end = model.content.length
                model.beginImage(ImageSelection(end, end), uri) { error("Expected direct input") }
            }
            await("Image import") { !model.busy && !model.pending && refs.findAll(model.content).count() == count + 1 }
            return refs.findAll(model.content).last().value
        } finally {
            image.recycle()
            resolver.delete(uri, null, null)
        }
    }

    private fun newNote(scenario: ActivityScenario<MainActivity>): MemoModel {
        lateinit var model: MemoModel
        scenario.onActivity { model = ViewModelProvider(it)[MemoModel::class.java] }
        await("Local space") { model.state.optJSONObject("profile")?.optString("kind") == "local" && !model.busy }
        scenario.onActivity { model.newNote() }
        await("New note") { model.editorOpen && model.canInsertImage && !model.busy && model.content.isEmpty() }
        return model
    }

    private fun seed(scenario: ActivityScenario<MainActivity>) {
        val model = newNote(scenario)
        val a = insert(scenario, model, Color.CYAN)
        val b = insert(scenario, model, Color.YELLOW)
        val tall = insert(scenario, model, Color.MAGENTA, tall = true)
        val last = insert(scenario, model, Color.GREEN)
        assertEquals(4, setOf(a, b, tall, last).size)
        val missing = "djhx:attachment/sha256/" + "0".repeat(64)
        val source = "![QA A]($a)\n\n![QA B]($b)\n\n![QA repeat]($a)\n\n" +
            "![QA remote](https://example.invalid/test.png)\n\n![QA tall]($tall)\n\n" +
            "![QA missing]($missing)\n\n" + "Space\n\n".repeat(45) + "![QA last]($last)"
        preview(scenario, model, source)
        await("Third image") { node("QA repeat")?.isVisibleToUser == true }
        assertFalse(node("QA last")?.isVisibleToUser == true)
    }

    private fun preview(scenario: ActivityScenario<MainActivity>, model: MemoModel, source: String) {
        scenario.onActivity {
            model.edit(source)
            val keyboard = it.getSystemService(InputMethodManager::class.java)
            keyboard.hideSoftInputFromWindow(it.window.decorView.windowToken, 0)
        }
        await("Saved sequence") { !model.busy && !model.pending && model.content == source }
        click(app.getString(R.string.preview))
    }

    // Use the host's safe bounds, not the floating dialog's potentially clipped window.
    private fun assertToolbars(scenario: ActivityScenario<MainActivity>, multiple: Boolean) {
        ui.waitForIdle(250, 4000)
        val safe = Rect()
        scenario.onActivity {
            val host = it.window.decorView
            val mask = WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout()
            val bars = checkNotNull(ViewCompat.getRootWindowInsets(host)).getInsets(mask)
            val origin = IntArray(2)
            host.getLocationOnScreen(origin)
            safe.set(bars.left, bars.top, host.width - bars.right, host.height - bars.bottom)
            safe.offset(origin[0], origin[1])
        }
        val top = listOf(R.string.close, R.string.viewer_copy, R.string.viewer_save_as, R.string.viewer_info)
        val bottom = listOf(
            R.string.viewer_zoom_out,
            R.string.viewer_zoom_in,
            R.string.viewer_original,
            R.string.viewer_fit
        )
        val arrows = if (multiple) listOf(R.string.viewer_previous, R.string.viewer_next) else emptyList()
        val minimum = (48 * app.resources.displayMetrics.density).toInt()
        // Accessibility rounds fractional Compose bounds outwards by up to one physical pixel.
        val rounded = Rect(safe).apply { inset(-1, -1) }
        for (id in bottom + top + arrows) {
            val label = app.getString(id)
            var target = checkNotNull(node(label)) { label }
            while (!target.isClickable && target.parent != null) target = target.parent
            val bounds = Rect().also { target.getBoundsInScreen(it) }
            assertTrue("$label clipped: $bounds outside $safe", rounded.contains(bounds))
            assertTrue("$label truncated: $bounds", bounds.width() >= minimum && bounds.height() >= minimum)
            // Reject double padding as well as clipped controls.
            if (id in top) assertEquals(label, safe.top.toDouble(), bounds.top.toDouble(), 1.0)
            if (id in bottom) assertEquals(label, safe.bottom.toDouble(), bounds.bottom.toDouble(), 1.0)
        }
    }

    @Test fun singleImageControlsFitAndCloseBackToPreview() {
        assumeTrue(InstrumentationRegistry.getArguments().getString("isolatedImagePaste") == "true")
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            val model = newNote(scenario)
            val image = insert(scenario, model, Color.MAGENTA, tall = true)
            preview(scenario, model, "![QA single]($image)")
            click("QA single")
            await("Single image") { node(app.getString(R.string.viewer_fit)) != null }
            assertNull(node(app.getString(R.string.viewer_next)))
            assertToolbars(scenario, multiple = false)
            click(app.getString(R.string.viewer_original))
            await("Original size") { node("100%") != null }
            click(app.getString(R.string.viewer_fit))
            await("Fit") { node("100%") == null }
            click(app.getString(R.string.close))
            await("Back to preview") {
                node(app.getString(R.string.viewer_fit)) == null && node("QA single")?.isVisibleToUser == true
            }
        }
    }

    private fun ready(label: String, position: Int) {
        await("Loaded $label") {
            node("$position / 6") != null && node(label) != null && node(app.getString(R.string.viewer_save_as)) != null
        }
        ui.waitForIdle(200, 4000)
    }

    private fun assertPixels(label: String, colors: List<Int>) {
        val rect = Rect().also { checkNotNull(node(label)).getBoundsInScreen(it) }
        val screen = checkNotNull(ui.takeScreenshot())
        val pixels = try { screen.copy(Bitmap.Config.ARGB_8888, false) } finally { screen.recycle() }
        try {
            colors.forEachIndexed { index, expected ->
                val y = rect.centerY() + (index - colors.size / 2) * (rect.height() * 45 / 100)
                val pixel = pixels.getPixel(rect.centerX(), y)
                for (shift in listOf(0, 8, 16)) {
                    assertEquals(
                        "$label sample $index",
                        ((expected shr shift) and 255).toDouble(),
                        ((pixel shr shift) and 255).toDouble(),
                        15.0
                    )
                }
            }
        } finally { pixels.recycle() }
    }

    private fun zoomAtTop() {
        val rect = Rect().also { checkNotNull(node("QA tall")).getBoundsInScreen(it) }
        repeat(2) {
            val start = SystemClock.uptimeMillis()
            for (action in listOf(MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP)) {
                val x = rect.exactCenterX()
                val y = rect.top + rect.height() * .05f
                val event = MotionEvent.obtain(start, SystemClock.uptimeMillis(), action, x, y, 0)
                event.source = InputDevice.SOURCE_TOUCHSCREEN
                try { assertTrue(ui.injectInputEvent(event, true)) } finally { event.recycle() }
                SystemClock.sleep(50)
            }
        }
        await("Original size") { node("100%") != null }
        assertNotNull(node("4 / 6"))
        // A centered zoom would hide the red top band. The double tap must keep it under the touch.
        ui.waitForIdle(200, 4000)
        assertPixels("QA tall", listOf(Color.RED, Color.MAGENTA, Color.MAGENTA))
    }

    private fun missing() {
        val retry = app.getString(R.string.viewer_retry)
        val unavailable = app.getString(R.string.image_unavailable, "QA missing")
        await("Missing image") { node("5 / 6") != null && node(unavailable) != null && node(retry) != null }
        assertNull(node(app.getString(R.string.viewer_save_as)))
        assertNull(node(app.getString(R.string.viewer_copy)))
        click(retry)
        ui.waitForIdle(300, 4000)
        await("Retry still missing") { node(unavailable) != null && node("5 / 6") != null }
    }

    /** A repeated attachment keeps its own position. Remote images are excluded and missing images retain their slots. */
    @Test fun tallMissingAndOffscreenPages() {
        assumeTrue(InstrumentationRegistry.getArguments().getString("isolatedImagePaste") == "true")
        val next = app.getString(R.string.viewer_next)
        val previous = app.getString(R.string.viewer_previous)
        val bands = listOf(Color.RED, Color.MAGENTA, Color.BLUE)
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            seed(scenario)
            click("QA repeat")
            ready("QA repeat", 3)
            assertToolbars(scenario, multiple = true)
            click(previous)
            ready("QA B", 2)
            assertPixels("QA B", listOf(Color.YELLOW))
            click(previous)
            ready("QA A", 1)
            assertFalse(checkNotNull(node(previous)).isEnabled)
            click(next)
            await("Second position") { node("2 / 6") != null }
            click(next)
            ready("QA repeat", 3)
            assertPixels("QA repeat", listOf(Color.CYAN))
            click(next)
            ready("QA tall", 4)
            assertPixels("QA tall", bands)
            zoomAtTop()
            click(next)
            missing()
            click(next)
            ready("QA last", 6)
            assertPixels("QA last", listOf(Color.GREEN))
            assertFalse(checkNotNull(node(next)).isEnabled)
            click(previous)
            await("Return through missing page") { node("5 / 6") != null }
            click(previous)
            ready("QA tall", 4)
            assertPixels("QA tall", bands)
            assertNull(node("100%"))
            inst.sendKeyDownUpSync(KeyEvent.KEYCODE_BACK)
            await("Return to original viewport") { node("QA repeat")?.isVisibleToUser == true }
            assertFalse(node("QA last")?.isVisibleToUser == true)
        }
    }
}
