package app.djhx.memo

import android.app.Activity
import android.content.ClipData
import android.content.Intent
import android.net.Uri
import androidx.activity.result.contract.ActivityResultContracts
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** Exercise actual Android picker result payloads before any URI is opened or passed to JNI. */
class ImagePickerContractTest {
    private val first = Uri.parse("content://fixture/one")
    private val second = Uri.parse("content://fixture/two")
    private val pickers = listOf(
        ImagePickerContract(ActivityResultContracts.PickMultipleVisualMedia(MAX_PICKED_IMAGES)),
        ImagePickerContract(ActivityResultContracts.OpenMultipleDocuments())
    )

    private fun batch(vararg extra: ClipData.Item): Intent = Intent().apply {
        data = first
        clipData = ClipData.newRawUri("fixture", first).apply { extra.forEach(::addItem) }
    }

    @Test fun preserveClipPositionsWithoutCountingMirroredDataTwice() {
        val images = batch(ClipData.Item(second), ClipData.Item(first))
        for (picker in pickers) {
            val picked = picker.parseResult(Activity.RESULT_OK, images).getOrThrow()
            assertEquals(listOf(first, second, first), picked?.uris)
            val single = picker.parseResult(Activity.RESULT_OK, Intent().setData(second)).getOrThrow()
            assertEquals(listOf(second), single?.uris)
            assertNull(picker.parseResult(Activity.RESULT_CANCELED, images).getOrThrow())
        }
    }

    @Test fun rejectWholeBatchForExcessPositionsOrUnreadableItems() {
        val limit = batch(*Array(MAX_PICKED_IMAGES - 1) { ClipData.Item(first) })
        val excess = batch(*Array(MAX_PICKED_IMAGES) { ClipData.Item(first) })
        for (picker in pickers) {
            assertEquals(MAX_PICKED_IMAGES, picker.parseResult(Activity.RESULT_OK, limit).getOrThrow()?.uris?.size)
            val error = picker.parseResult(Activity.RESULT_OK, excess).exceptionOrNull()
            assertEquals("ATTACHMENT_BATCH_LIMIT", (error as CoreFailure).code)
            val missing = batch(ClipData.Item("missing URI"), ClipData.Item(second))
            val invalid = batch(ClipData.Item(Uri.parse("file:///fixture.png")))
            val ambiguous = batch(ClipData.Item(second)).setData(Uri.parse("content://fixture/other"))
            for (intent in listOf(missing, invalid, ambiguous, Intent(), null)) {
                val failure = picker.parseResult(Activity.RESULT_OK, intent).exceptionOrNull()
                assertEquals("ATTACHMENT_READ_FAILED", (failure as CoreFailure).code)
            }
        }
    }
}
