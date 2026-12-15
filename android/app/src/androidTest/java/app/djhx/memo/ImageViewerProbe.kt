package app.djhx.memo

import android.graphics.Bitmap
import android.graphics.Color
import android.graphics.Rect
import android.os.Bundle
import android.os.SystemClock
import android.view.InputDevice
import android.view.MotionEvent
import android.view.accessibility.AccessibilityNodeInfo
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.Assert.*
import java.util.UUID

/** Real dialog, touch events and DocumentsUI. Host compares the returned filename to the authorized digest. */
internal fun verifyImageViewer(
    node: (String) -> AccessibilityNodeInfo?,
    await: (() -> Boolean) -> Unit,
    model: MemoModel
) = ViewerProbe(node, await).verify(model)

private class ViewerProbe(private val node: (String) -> AccessibilityNodeInfo?, private val await: (() -> Boolean) -> Unit) {
    private val inst = InstrumentationRegistry.getInstrumentation()
    private val ui = inst.uiAutomation
    private fun click(vararg labels: String) {
        await { labels.any { node(it) != null } }
        var n = labels.firstNotNullOf { node(it) }
        while (!n.isClickable && n.parent != null) n = n.parent
        assertTrue(n.performAction(AccessibilityNodeInfo.ACTION_CLICK))
    }
    private fun saveButton() = node("Save image as…") ?: node("图片另存为…")
    fun verify(model: MemoModel) {
        click("QA block")
        await { saveButton() != null && node("1 / 2") != null }
        verifyDoubleTap()
        click("Next image", "下一张")
        await { saveButton() != null && node("2 / 2") != null }
        click("Image information", "图片信息")
        await { node("File size") != null || node("文件大小") != null }
        inst.sendKeyDownUpSync(android.view.KeyEvent.KEYCODE_BACK)
        await { node("File size") == null && node("文件大小") == null && node("2 / 2") != null }
        click("Previous image", "上一张")
        await { saveButton() != null && node("1 / 2") != null }
        val context = inst.targetContext
        val manager = context.getSystemService(android.content.ClipboardManager::class.java)
        // A previous instrumentation process can leave an expired URI in the
        // OS clipboard. Require this click to replace it with a new grant.
        val before = manager.primaryClip?.getItemAt(0)?.uri
        click("Copy image", "复制图片")
        await {
            val item = manager.primaryClip?.getItemAt(0)
            item?.uri?.authority == context.packageName + ".clipboard-images" &&
                item.uri != before && item.text == null && saveButton()?.isEnabled == true
        }
        val clip = checkNotNull(manager.primaryClip)
        val uri = checkNotNull(clip.getItemAt(0).uri)
        assertTrue(clip.description.hasMimeType("image/*"))
        assertEquals(1, clip.itemCount)
        inst.sendKeyDownUpSync(android.view.KeyEvent.KEYCODE_BACK)
        await { saveButton() == null && node("QA block")?.isVisibleToUser == true }
        // A copy must still work after dismissing the viewer. The recipient
        // gets only the current image, never text or a writable file.
        val resolver = context.contentResolver
        val bytes = checkNotNull(resolver.openInputStream(uri)).use { it.readBytes() }
        val digest = java.security.MessageDigest.getInstance(
            "SHA-256"
        ).digest(bytes).joinToString("") { "%02x".format(it) }
        assertTrue(model.content.contains("sha256/" + digest))
        assertThrows(java.io.FileNotFoundException::class.java) { resolver.openOutputStream(uri)?.close() }
        assertNull(resolver.getType(uri.buildUpon().appendPath("other").build()))
        ui.waitForIdle(300, 5000)
        tapInlineImage()
        await { saveButton() != null && node("2 / 2") != null }
        verifyPinch()
        verifySave(model)
    }

    private fun verifyDoubleTap() {
        ui.waitForIdle(250, 4000)
        val rect = Rect().also { checkNotNull(node("QA block")).getBoundsInScreen(it) }
        val x = rect.exactCenterX() + rect.width() / 8f
        val y = rect.exactCenterY()
        fun doubleTap() {
            repeat(2) {
                val start = SystemClock.uptimeMillis()
                for (action in listOf(MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP)) {
                    val tap = MotionEvent.obtain(start, SystemClock.uptimeMillis(), action, x, y, 0)
                    tap.source = InputDevice.SOURCE_TOUCHSCREEN
                    try { assertTrue(ui.injectInputEvent(tap, true)) } finally { tap.recycle() }
                    SystemClock.sleep(50)
                }
            }
        }
        assertNull(node("100%"))
        doubleTap()
        await { node("100%") != null }
        doubleTap()
        await { saveButton() != null && node("100%") == null }
    }

    private fun screenshot(): Bitmap = checkNotNull(ui.takeScreenshot()).let { raw ->
        try { raw.copy(Bitmap.Config.ARGB_8888, false) } finally { raw.recycle() }
    }

    private fun tapInlineImage() {
        // InlineTextContent is merged with the surrounding paragraph in the accessibility tree.
        // Tap the actual displayed thumbnail below the standalone fixture, not a composable callback.
        val thumb = Rect()
        val previous = Rect()
        await {
            val block = Rect()
            node("QA block")?.getBoundsInScreen(block)
            if (block.isEmpty) return@await false
            previous.set(thumb)
            thumb.setEmpty()
            val screen = screenshot()
            try {
                for (y in block.bottom.coerceAtLeast(0) until screen.height step 6) {
                    val row = Rect()
                    for (x in 0 until screen.width step 6) {
                        val pixel = screen.getPixel(x, y)
                        if (Color.red(pixel) < 12 && Color.green(pixel) > 240 && Color.blue(pixel) > 240) {
                            row.union(
                                x,
                                y,
                                x + 1,
                                y + 1
                            )
                        }
                    }
                    if (row.width() in screen.width / 12..screen.width / 2) thumb.union(row)
                }
            } finally { screen.recycle() }
            // Closing a viewer can update accessibility before the window has finished animating.
            thumb.height() > 12 && thumb == previous
        }
        val time = SystemClock.uptimeMillis()
        for (action in listOf(MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP)) {
            // Let Compose process the press before the release, as on an actual short touch.
            if (action == MotionEvent.ACTION_UP) SystemClock.sleep(60)
            val tap = MotionEvent.obtain(
                time,
                SystemClock.uptimeMillis(),
                action,
                thumb.exactCenterX(),
                thumb.exactCenterY(),
                0
            )
            tap.source = InputDevice.SOURCE_TOUCHSCREEN
            try { assertTrue(ui.injectInputEvent(tap, true)) } finally { tap.recycle() }
        }
    }

    private fun verifyPinch() {
        val rect = Rect().also { checkNotNull(node("QA inline")).getBoundsInScreen(it) }
        val x = rect.centerX()
        val y = rect.centerY()
        fun cyanHeight(): Int {
            val shot = screenshot()
            try {
                return (rect.top.coerceAtLeast(0) until minOf(rect.bottom, shot.height)).count {
                    val p = shot.getPixel(x, it)
                    Color.red(p) < 12 && Color.green(p) > 240 && Color.blue(p) > 240
                }
            } finally { shot.recycle() }
        }
        val before = cyanHeight()
        assertTrue(before > 0)
        val down = SystemClock.uptimeMillis()
        fun touch(action: Int, count: Int, distance: Int) {
            val ids = Array(count) { i ->
                MotionEvent.PointerProperties().apply {
                    id = i
                    toolType = MotionEvent.TOOL_TYPE_FINGER
                }
            }
            val coords = Array(count) { i ->
                MotionEvent.PointerCoords().apply {
                    this.x = (if (i == 0) x - distance else x + distance).toFloat()
                    this.y = y.toFloat()
                    pressure = 1f
                    size = 1f
                }
            }
            val ev = MotionEvent.obtain(
                down, SystemClock.uptimeMillis(), action, count, ids, coords, 0, 0, 1f, 1f, 0, 0, InputDevice.SOURCE_TOUCHSCREEN, 0
            )
            try { assertTrue(ui.injectInputEvent(ev, true)) } finally { ev.recycle() }
        }
        touch(MotionEvent.ACTION_DOWN, 1, 30)
        touch(MotionEvent.ACTION_POINTER_DOWN or (1 shl MotionEvent.ACTION_POINTER_INDEX_SHIFT), 2, 30)
        for (distance in 40..100 step 10) touch(MotionEvent.ACTION_MOVE, 2, distance)
        touch(MotionEvent.ACTION_POINTER_UP or (1 shl MotionEvent.ACTION_POINTER_INDEX_SHIFT), 2, 100)
        touch(MotionEvent.ACTION_UP, 1, 100)
        await { cyanHeight() > before * 1.25 }
    }

    private fun verifySave(model: MemoModel) {
        click("Save image as…", "图片另存为…")
        fun findEdit(n: AccessibilityNodeInfo?): AccessibilityNodeInfo? {
            if (n == null) return null
            if (n.isEditable) return n
            return (0 until n.childCount).firstNotNullOfOrNull { findEdit(n.getChild(it)) }
        }
        await { ui.rootInActiveWindow?.packageName?.endsWith("documentsui") == true && findEdit(ui.rootInActiveWindow) != null }
        inst.sendKeyDownUpSync(android.view.KeyEvent.KEYCODE_BACK)
        await { saveButton()?.isEnabled == true && ui.rootInActiveWindow?.packageName?.endsWith("documentsui") != true }
        assertNull(node("Image saved") ?: node("图片已保存"))
        click("Save image as…", "图片另存为…")
        await { ui.rootInActiveWindow?.packageName?.endsWith("documentsui") == true && findEdit(ui.rootInActiveWindow) != null }
        val edit = checkNotNull(findEdit(ui.rootInActiveWindow))
        val filename = "memo-viewer-${UUID.randomUUID()}." + edit.text.toString().substringAfterLast('.')
        assertTrue(
            edit.performAction(
                AccessibilityNodeInfo.ACTION_SET_TEXT,
                Bundle().apply {
                    putCharSequence(AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE, filename)
                }
            )
        )
        click("Save", "SAVE", "保存")
        await { node("Image saved") != null || node("图片已保存") != null }
        inst.sendStatus(
            2,
            Bundle().apply {
                putString("viewer_filename", filename)
                putString("viewer_digest", Regex("sha256/([a-f0-9]{64})").find(model.content)!!.groupValues[1])
            }
        )
    }
}
