package app.djhx.memo

import android.content.ClipData
import android.content.ClipboardManager
import android.content.ContentValues
import android.graphics.Bitmap
import android.graphics.Color
import android.graphics.Rect
import android.os.SystemClock
import android.provider.MediaStore
import android.view.View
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
        return InstrumentationRegistry.getInstrumentation().uiAutomation.rootInActiveWindow?.let(::visit)
    }

    private fun field(parent: View): EditText? {
        if (parent is EditText && parent.isShown) return parent
        if (parent is ViewGroup) for (i in 0 until parent.childCount) field(parent.getChildAt(i))?.let { return it }
        return null
    }

    @Test fun pasteAtSelectionStoresOneBoundedImage() = exercise(true)

    @Test fun standaloneUsesIntrinsicRatioBeyondInlineSize() = exercise(false)

    @Test fun actualLongPressMenuOffersImagePaste() = exercise(true, fromMenu = true)

    private fun exercise(usingClipboard: Boolean, fromMenu: Boolean = false) {
        assumeTrue(InstrumentationRegistry.getArguments().getString("isolatedImagePaste") == "true")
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
            val image = Bitmap.createBitmap(2560, 1440, Bitmap.Config.ARGB_8888)
            image.eraseColor(Color.CYAN)
            checkNotNull(
                resolver.openOutputStream(uri)
            ).use { assertTrue(image.compress(Bitmap.CompressFormat.PNG, 100, it)) }
            image.recycle()
            ActivityScenario.launch(MainActivity::class.java).use { scenario ->
                lateinit var model: MemoModel
                scenario.onActivity { model = ViewModelProvider(it)[MemoModel::class.java] }
                await { model.state.optJSONObject("profile")?.optString("id") == "local" && !model.busy }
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
                scenario.onActivity { a ->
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
                    val actual = manager.primaryClip
                    val textOffered = actual?.description?.hasMimeType("text/*")
                    assertTrue(
                        "Expected OS image clip: present=${actual != null}, " +
                            "text=$textOffered, " +
                            "fixture=${actual?.getItemAt(0)?.uri == uri}",
                        actual?.description?.hasMimeType("image/*") == true
                    )
                    if (fromMenu) assertTrue(input.performLongClick()) else assertTrue(input.onTextContextMenuItem(android.R.id.paste))
                }
                if (fromMenu) {
                    fun pasteItem() = node("Paste") ?: node("粘贴") ?: node("PASTE")
                    await { pasteItem() != null }
                    var item = checkNotNull(pasteItem())
                    while (!item.isClickable && item.parent != null) item = item.parent
                    assertTrue(item.performAction(AccessibilityNodeInfo.ACTION_CLICK))
                }
                await {
                    assertNull(
                        "Paste must not fail",
                        model.message?.let { app.getString(it.resource) }
                    )
                    !model.busy && model.content.contains("djhx:attachment/sha256/")
                }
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
                if (usingClipboard) return@use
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
            }
        } finally { resolver.delete(uri, null, null) }
    }
}
