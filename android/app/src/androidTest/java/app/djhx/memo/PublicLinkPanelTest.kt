package app.djhx.memo

import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.Context
import android.content.res.Configuration
import android.graphics.Rect
import android.os.Build
import android.os.Bundle
import android.os.SystemClock
import android.view.accessibility.AccessibilityNodeInfo
import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.systemBarsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import java.util.concurrent.ConcurrentLinkedQueue

/** Exercises the actual Compose selection and clipboard actions without issuing a public link. */
@RunWith(AndroidJUnit4::class)
class PublicLinkPanelTest {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val first = "https://memo.example/s/ABCDEFGH1234"
    private val next = "https://memo.example/s/ZYXWVUTS5678"

    private fun node(label: String): AccessibilityNodeInfo? {
        fun find(item: AccessibilityNodeInfo): AccessibilityNodeInfo? {
            if (item.text?.toString() == label || item.contentDescription?.toString() == label) return item
            for (index in 0 until item.childCount) {
                item.getChild(index)?.let { child -> find(child)?.let { return it } }
            }
            return null
        }
        return instrumentation.uiAutomation.rootInActiveWindow?.let(::find)
    }

    private fun waitFor(condition: () -> Boolean) {
        val until = SystemClock.elapsedRealtime() + 10000
        while (SystemClock.elapsedRealtime() < until) {
            if (condition()) return
            SystemClock.sleep(50)
        }
        error("Public link control did not settle")
    }

    private fun button(label: String): AccessibilityNodeInfo {
        waitFor { node(label) != null }
        var item = checkNotNull(node(label))
        while (!item.isClickable && item.parent != null) item = item.parent
        return item
    }

    private fun click(label: String) {
        assertTrue(button(label).performAction(AccessibilityNodeInfo.ACTION_CLICK))
    }

    private fun selectDomain() {
        waitFor { node(first) != null }
        val target = checkNotNull(node(first))
        val start = first.indexOf("memo.example")
        val end = start + "memo.example".length
        if (target.textSelectionStart == start && target.textSelectionEnd == end) return
        val range = Bundle().apply {
            putInt(AccessibilityNodeInfo.ACTION_ARGUMENT_SELECTION_START_INT, start)
            putInt(AccessibilityNodeInfo.ACTION_ARGUMENT_SELECTION_END_INT, end)
        }
        assertTrue(target.performAction(AccessibilityNodeInfo.ACTION_SET_SELECTION, range))
        waitFor {
            node(first)?.let { it.textSelectionStart == start && it.textSelectionEnd == end } == true
        }
    }

    private fun checkClip(clipboard: ClipboardManager, expected: String) {
        // Never include the previous clipboard or the copied text in assertion messages.
        waitFor {
            val clip = clipboard.primaryClip
            clip != null && clip.itemCount == 1 && clip.getItemAt(0).text?.toString() == expected &&
                (Build.VERSION.SDK_INT < 33 || clip.description.extras?.getBoolean(ClipDescription.EXTRA_IS_SENSITIVE) == true)
        }
    }

    private fun verifyCopy(labels: Context, clipboard: ClipboardManager) {
        val copy = labels.getString(R.string.share_copy)
        val icon = Rect().also { button(copy).getBoundsInScreen(it) }
        val field = checkNotNull(node(first))
        val address = Rect().also { field.getBoundsInScreen(it) }
        assertTrue(!address.isEmpty && address.right <= icon.left && icon.centerY() in address.top..address.bottom)
        val edit = Bundle().apply {
            putCharSequence(AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE, "replacement")
        }
        field.performAction(AccessibilityNodeInfo.ACTION_SET_TEXT, edit)
        instrumentation.waitForIdleSync()
        selectDomain()
        assertTrue(checkNotNull(node(first)).performAction(AccessibilityNodeInfo.ACTION_COPY))
        checkClip(clipboard, "memo.example")
        instrumentation.waitForIdleSync()
        selectDomain()
        click(copy)
        checkClip(clipboard, first)
    }

    @Test fun partialCopyAndFullCopyStayBoundToTheCurrentReadOnlyLink() {
        val current = mutableStateOf(first)
        val actions = ConcurrentLinkedQueue<String>()
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            lateinit var labels: Context
            scenario.onActivity { activity ->
                val language = activity.presentation.preferences.language
                labels = activity.createConfigurationContext(
                    Configuration(activity.resources.configuration).apply { setLocale(displayLocale(language, locales[0])) }
                )
                activity.setContent {
                    MemoPresentation(activity.presentation) {
                        Column(Modifier.systemBarsPadding().verticalScroll(rememberScrollState()).padding(20.dp)) {
                            PublishedNoteLink(
                                url = current.value,
                                expires = "Expires Jun 12, 2030 · Asia/Shanghai",
                                canRotate = current.value == first,
                                showImageDetails = false,
                                onRefresh = { current.value = next },
                                onRotate = { actions.add("rotate") },
                                onRevoke = { actions.add("revoke") }
                            )
                        }
                    }
                }
            }
            waitFor { node(first) != null }
            val clipboard = labels.getSystemService(ClipboardManager::class.java)
            var previous: ClipData? = null
            scenario.onActivity { previous = clipboard.primaryClip }
            try {
                verifyCopy(labels, clipboard)
                click(labels.getString(R.string.share_rotate))
                click(labels.getString(R.string.share_refresh))
                waitFor { node(next) != null && node(first) == null }
                val fresh = checkNotNull(node(next))
                assertEquals(fresh.textSelectionStart, fresh.textSelectionEnd)
                assertTrue(node(labels.getString(R.string.share_rotate)) == null)
                checkClip(clipboard, first)
                click(labels.getString(R.string.share_copy))
                checkClip(clipboard, next)
                click(labels.getString(R.string.share_revoke))
                assertEquals(listOf("rotate", "revoke"), actions.toList())
            } finally {
                scenario.onActivity { previous?.let(clipboard::setPrimaryClip) ?: clipboard.clearPrimaryClip() }
            }
        }
    }
}
