package app.djhx.memo

import android.content.ClipData
import android.content.Intent
import android.net.Uri
import androidx.test.ext.junit.runners.AndroidJUnit4
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class IncomingShareTest {
    private val first = Uri.parse("content://incoming.test/images/one")
    private val second = Uri.parse("content://incoming.test/images/two")

    private fun mirrored(items: List<Uri>): Intent = Intent(Intent.ACTION_SEND_MULTIPLE).apply {
        type = "image/*"
        addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        putParcelableArrayListExtra(Intent.EXTRA_STREAM, ArrayList(items))
        clipData = ClipData.newRawUri("fixture", items.first()).also { clip ->
            items.drop(1).forEach { clip.addItem(ClipData.Item(it)) }
        }
    }

    @Test fun mirrorDoesNotDuplicateOrCollapseRepeats() {
        val items = List(9) { if (it % 3 == 0) first else second }
        val intent = mirrored(items)
        assertEquals(items, incomingParts(intent).second)
        intent.clipData = ClipData.newRawUri("different", first)
        assertTrue(runCatching { incomingParts(intent) }.isFailure)
    }

    @Test fun readGrantMustBeCurrentAndNarrow() {
        val flags = listOf(
            Intent.FLAG_GRANT_WRITE_URI_PERMISSION,
            Intent.FLAG_GRANT_PREFIX_URI_PERMISSION,
            Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION
        )
        val source = mirrored(listOf(first))
        for (extra in flags) {
            source.flags = Intent.FLAG_GRANT_READ_URI_PERMISSION or extra
            assertTrue(runCatching { incomingParts(source) }.isFailure)
        }
        source.flags = 0
        assertTrue(runCatching { incomingParts(source) }.isFailure)
    }

    @Test fun tenEqualItemsStillExceedTheLimit() {
        assertTrue(runCatching { incomingParts(mirrored(List(10) { first })) }.isFailure)
    }

    @Test fun nestedActionsAndConflictingTextAreRejected() {
        val source = Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, "Hello")
        assertEquals("Hello", incomingParts(source).first)
        source.clipData = ClipData.newPlainText("caption", "different")
        assertTrue(runCatching { incomingParts(source) }.isFailure)
        source.clipData = ClipData.newIntent("nested", Intent(Intent.ACTION_VIEW))
        assertTrue(runCatching { incomingParts(source) }.isFailure)
    }

    @Test fun typedCaptionArrayMustMatchImageCountAndAgree() {
        val intent = mirrored(listOf(first, second))
        intent.putCharSequenceArrayListExtra(Intent.EXTRA_TEXT, arrayListOf("same", "same"))
        assertEquals("same", incomingParts(intent).first)
        intent.putCharSequenceArrayListExtra(Intent.EXTRA_TEXT, arrayListOf("one", "two"))
        assertTrue(runCatching { incomingParts(intent) }.isFailure)
        intent.putCharSequenceArrayListExtra(Intent.EXTRA_TEXT, arrayListOf("one"))
        assertTrue(runCatching { incomingParts(intent) }.isFailure)
        intent.putExtra(Intent.EXTRA_TEXT, first)
        assertTrue(runCatching { incomingParts(intent) }.isFailure)
    }

    @Test fun captionAndMirroredImageAreOnePayload() {
        val source = Intent(Intent.ACTION_SEND).setType("image/jpeg")
            .putExtra(Intent.EXTRA_TEXT, "中文\r\n🙂")
            .putExtra(Intent.EXTRA_STREAM, first)
            .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        source.clipData = ClipData.newRawUri("fixture", first)
        assertEquals("中文\n🙂" to listOf(first), incomingParts(source))
    }
}
