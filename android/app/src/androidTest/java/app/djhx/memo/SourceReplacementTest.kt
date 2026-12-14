package app.djhx.memo

import android.os.SystemClock
import android.text.Editable
import android.text.TextWatcher
import android.widget.EditText
import android.widget.ScrollView
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class SourceReplacementTest {
    @Test fun oneNativeUndoRestoresEveryHit() {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        lateinit var editor: EditText
        lateinit var host: SourceFindHost
        val source = "草稿 One one stone"
        instrumentation.runOnMainSync {
            editor = EditText(instrumentation.targetContext)
            editor.setText(source)
            host = SourceFindHost(editor, ScrollView(editor.context), 0)
            editor.addTextChangedListener(object : TextWatcher {
                override fun beforeTextChanged(s: CharSequence?, start: Int, count: Int, after: Int) = Unit
                override fun onTextChanged(s: CharSequence?, start: Int, before: Int, count: Int) = Unit
                override fun afterTextChanged(s: Editable?) = host.refresh()
            })
            host.configure(FindOptions(whole = true))
            host.search("one")
            assertEquals(2, host.total)
            host.replace("two", all = true)
        }
        val deadline = SystemClock.elapsedRealtime() + 5000
        var pending = true
        while (pending && SystemClock.elapsedRealtime() < deadline) {
            SystemClock.sleep(30)
            instrumentation.runOnMainSync { pending = host.computing }
        }
        instrumentation.runOnMainSync {
            assertEquals("草稿 two two stone", editor.text.toString())
            assertTrue(editor.onTextContextMenuItem(android.R.id.undo))
            assertEquals(source, editor.text.toString())
            editor.isEnabled = false
            host.replace("", all = true)
            assertEquals(source, editor.text.toString())
            host.close()
        }
    }
}
