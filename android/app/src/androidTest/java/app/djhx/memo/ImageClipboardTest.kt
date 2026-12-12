package app.djhx.memo

import android.accessibilityservice.AccessibilityServiceInfo
import android.content.ClipData
import android.content.ClipboardManager
import android.content.ContentValues
import android.graphics.Bitmap
import android.graphics.Color
import android.graphics.Rect
import android.net.Uri
import android.os.SystemClock
import android.provider.MediaStore
import android.view.InputDevice
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import android.view.ViewGroup
import android.view.accessibility.AccessibilityNodeInfo
import android.widget.EditText
import androidx.lifecycle.ViewModelProvider
import androidx.test.core.app.ActivityScenario
import androidx.test.core.app.ApplicationProvider
import androidx.test.platform.app.InstrumentationRegistry
import kotlinx.coroutines.runBlocking
import org.junit.Assert.*
import org.junit.Assume.assumeTrue
import org.junit.Test

/** Run only in a disposable Android user: exercises the actual native paste action, bitmap and JNI. */
class ImageClipboardTest {
    private fun await(check: () -> Boolean) {
        val end = SystemClock.elapsedRealtime() + 30000
        while (!check() && SystemClock.elapsedRealtime() < end) SystemClock.sleep(100)
        assertTrue("Expected editor state was not reached", check())
    }

    private fun node(label: String): AccessibilityNodeInfo? {
        fun visit(n: AccessibilityNodeInfo): AccessibilityNodeInfo? {
            if (n.text?.toString() == label || n.contentDescription?.toString() == label) return n
            for (i in 0 until n.childCount) n.getChild(i)?.let { visit(it)?.let { match -> return match } }
            return null
        }
        val automation = InstrumentationRegistry.getInstrumentation().uiAutomation
        return automation.rootInActiveWindow?.let(::visit)
            ?: automation.windows.firstNotNullOfOrNull { it.root?.let(::visit) }
    }

    private fun field(parent: View): EditText? {
        if (parent is EditText && parent.isShown) return parent
        if (parent is ViewGroup) for (i in 0 until parent.childCount) field(parent.getChildAt(i))?.let { return it }
        return null
    }

    private fun assertImageClip(manager: ClipboardManager, uri: Uri) {
        val actual = manager.primaryClip
        val png = actual?.description?.hasMimeType("image/png") == true
        assertTrue("System clipboard no longer offers the fixture PNG", png)
        assertEquals(1, actual!!.itemCount)
        assertTrue("Clipboard URI changed", actual.getItemAt(0).uri == uri)
    }

    private fun touch(x: Float, y: Float, holdMillis: Long) {
        val start = SystemClock.uptimeMillis()
        val automation = InstrumentationRegistry.getInstrumentation().uiAutomation
        fun send(action: Int) {
            val event = MotionEvent.obtain(start, SystemClock.uptimeMillis(), action, x, y, 0)
            try {
                event.source = InputDevice.SOURCE_TOUCHSCREEN
                assertTrue("Touch not injected", automation.injectInputEvent(event, true))
            } finally { event.recycle() }
        }
        send(MotionEvent.ACTION_DOWN)
        try { SystemClock.sleep(holdMillis) } finally { send(MotionEvent.ACTION_UP) }
    }

    private fun pasteFromToolbar(scenario: ActivityScenario<MainActivity>, input: EditText, model: MemoModel, uri: Uri) {
        // A single write must survive both the wait and the actual floating toolbar.
        repeat(4) {
            SystemClock.sleep(500)
            scenario.onActivity { a -> assertImageClip(a.getSystemService(ClipboardManager::class.java), uri) }
        }
        var x = 0f
        var y = 0f
        scenario.onActivity {
            input.setSelection(3)
            val origin = IntArray(2).also(input::getLocationOnScreen)
            x = origin[0] + input.totalPaddingLeft + input.layout.getPrimaryHorizontal(3) - input.scrollX + 1
            y = origin[1] + input.totalPaddingTop + input.layout.getLineBottom(0) / 2f - input.scrollY
            val visible = Rect().also { input.getGlobalVisibleRect(it) }
            assertTrue(visible.contains(x.toInt(), y.toInt()))
        }
        touch(x, y, ViewConfiguration.getLongPressTimeout() + 250L)
        fun pasteItem() = node("Paste") ?: node("粘贴") ?: node("PASTE")
        await { pasteItem() != null }
        scenario.onActivity { a ->
            assertImageClip(a.getSystemService(ClipboardManager::class.java), uri)
            assertEquals("前🙂替换后", model.content)
        }
        var item = checkNotNull(pasteItem())
        while (!item.isClickable && item.parent != null) item = item.parent
        assertTrue("Paste menu item must be enabled and visible", item.isEnabled && item.isVisibleToUser)
        val bounds = Rect().also(item::getBoundsInScreen)
        assertFalse(bounds.isEmpty)
        touch(bounds.exactCenterX(), bounds.exactCenterY(), 60)
    }

    private fun prepareInsertion(
        scenario: ActivityScenario<MainActivity>,
        input: EditText,
        model: MemoModel,
        uri: Uri,
        usingClipboard: Boolean,
        fromMenu: Boolean
    ) = scenario.onActivity { a ->
        assertTrue(input.hasWindowFocus() && input.hasFocus() && input.isEnabled)
        assertTrue(input.text.toString() == model.content && model.canInsertImage && !model.busy)
        input.setSelection(3, 5)
        if (!usingClipboard) {
            // Independent layout test: seed through the existing, fenced picker transaction.
            model.beginImage(ImageSelection(3, 5)) { token ->
                a.window.decorView.post { model.completeImage(token, uri) }
            }
            return@onActivity
        }
        val manager = a.getSystemService(ClipboardManager::class.java)
        manager.setPrimaryClip(ClipData("test", arrayOf("image/png"), ClipData.Item(uri)))
        assertImageClip(manager, uri)
        if (!fromMenu) assertTrue(input.onTextContextMenuItem(android.R.id.paste))
    }

    private fun assertPastedBitmap(model: MemoModel) = runBlocking {
        val note = checkNotNull(model.selected)
        val gateway = checkNotNull(model.imageGateway)
        val nodes = gateway.previewImages("local", note.getString("id"), note.getString("generation"))
        val pasted = nodes.single()
        assertEquals(2048u, pasted.width)
        assertEquals(1152u, pasted.height)
        val decoded = checkNotNull(gateway.decodeImage(checkNotNull(pasted.`object`)))
        try {
            val pixel = decoded.getPixel(decoded.width / 2, decoded.height / 2)
            assertTrue(Color.red(pixel) < 8 && Color.blue(pixel) > 247 && Color.green(pixel) > 247)
        } finally { decoded.recycle() }
    }

    @Test fun pasteAtSelectionStoresOneBoundedImage() = exercise(true)

    @Test fun standaloneUsesIntrinsicRatioBeyondInlineSize() = exercise(false)

    @Test fun actualLongPressMenuOffersImagePaste() = exercise(true, fromMenu = true)

    @Test fun openBothImagesZoomAndSave() = exercise(false) { verifyImageViewer(::node, ::await, it) }

    private fun insertAndAwait(
        scenario: ActivityScenario<MainActivity>,
        input: EditText,
        model: MemoModel,
        uri: Uri,
        usingClipboard: Boolean,
        fromMenu: Boolean
    ) {
        try {
            prepareInsertion(scenario, input, model, uri, usingClipboard, fromMenu)
            if (fromMenu) pasteFromToolbar(scenario, input, model, uri)
            await {
                assertNull(
                    "Paste must not fail",
                    model.message?.let { resource ->
                        ApplicationProvider.getApplicationContext<MemoApplication>().getString(resource.resource)
                    }
                )
                !model.busy && model.content.contains("djhx:attachment/sha256/")
            }
        } finally {
            if (usingClipboard) {
                scenario.onActivity { activity ->
                    // Retire our own grant before deleting its MediaStore image while the window still has focus.
                    val manager = activity.getSystemService(ClipboardManager::class.java)
                    val clip = manager.primaryClip
                    if (clip?.itemCount == 1 && clip.getItemAt(0).uri == uri) manager.clearPrimaryClip()
                }
            }
        }
    }

    private fun exercise(usingClipboard: Boolean, fromMenu: Boolean = false, onPreview: (MemoModel) -> Unit = {}) {
        assumeTrue(InstrumentationRegistry.getArguments().getString("isolatedImagePaste") == "true")
        val automation = InstrumentationRegistry.getInstrumentation().uiAutomation
        val previousFlags = automation.serviceInfo.flags
        val app = ApplicationProvider.getApplicationContext<MemoApplication>()
        val resolver = app.contentResolver
        val uri = checkNotNull(
            resolver.insert(
                MediaStore.Images.Media.EXTERNAL_CONTENT_URI,
                ContentValues().apply {
                    put(MediaStore.Images.Media.DISPLAY_NAME, "memo-paste-test.png")
                    put(MediaStore.Images.Media.MIME_TYPE, "image/png")
                }
            )
        )
        try {
            if (fromMenu) {
                automation.serviceInfo = automation.serviceInfo.apply {
                    flags = flags or AccessibilityServiceInfo.FLAG_RETRIEVE_INTERACTIVE_WINDOWS
                }
            }
            val image = Bitmap.createBitmap(2560, 1440, Bitmap.Config.ARGB_8888)
            image.eraseColor(Color.CYAN)
            checkNotNull(
                resolver.openOutputStream(uri)
            ).use { assertTrue(image.compress(Bitmap.CompressFormat.PNG, 100, it)) }
            image.recycle()
            ActivityScenario.launch(MainActivity::class.java).use { scenario ->
                lateinit var model: MemoModel
                scenario.onActivity { model = ViewModelProvider(it)[MemoModel::class.java] }
                await { model.state.optJSONObject("profile")?.optString("kind") == "local" && !model.busy }
                scenario.onActivity { model.newNote() }
                await { model.editorOpen && !model.busy }
                lateinit var input: EditText
                await {
                    var found = false
                    scenario.onActivity { a ->
                        field(
                            a.window.decorView
                        )?.let {
                            input = it
                            found = true
                        }
                    }
                    found
                }
                scenario.onActivity {
                    input.requestFocus()
                    input.setText("前🙂替换后")
                }
                await { model.content == "前🙂替换后" && !model.pending && model.canInsertImage }
                insertAndAwait(scenario, input, model, uri, usingClipboard, fromMenu)
                if (!fromMenu) {
                    assertTrue(model.content.startsWith("前🙂"))
                    assertTrue(model.content.endsWith("后"))
                    assertFalse(model.content.contains("替换"))
                }
                val bytes =
                    runBlocking {
                        app.gateway.obj(
                            "local_image_usage",
                            "profile_id" to "local"
                        ).getLong("local_bytes")
                    }
                assertTrue(bytes > 0)
                if (usingClipboard) {
                    assertPastedBitmap(model)
                    return@use
                }
                val ref = Regex("djhx:attachment/sha256/[0-9a-f]{64}").find(model.content)!!.value
                scenario.onActivity {
                    model.edit(
                        "![QA block]($ref)\n\nBefore ![QA inline]($ref) after"
                    )
                }
                await { !model.pending && !model.busy }
                scenario.onActivity { a ->
                    a.getSystemService(
                        android.view.inputmethod.InputMethodManager::class.java
                    ).hideSoftInputFromWindow(input.windowToken, 0)
                }
                fun previewButton() = node("Preview") ?: node("预览")
                await { previewButton() != null }
                var button = checkNotNull(previewButton())
                while (!button.isClickable && button.parent != null) button = button.parent
                assertTrue(button.performAction(AccessibilityNodeInfo.ACTION_CLICK))
                await { node("QA block") != null }
                val bounds = Rect().also { node("QA block")!!.getBoundsInScreen(it) }
                assertTrue("Standalone image must not retain the old inline width", bounds.width() > input.width * .7)
                assertEquals(16.0 / 9, bounds.width().toDouble() / bounds.height(), .05)
                onPreview(model)
            }
        } finally {
            if (fromMenu) automation.serviceInfo = automation.serviceInfo.apply { flags = previousFlags }
            resolver.delete(uri, null, null)
        }
    }
}
