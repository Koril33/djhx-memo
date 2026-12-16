package app.djhx.memo

import org.commonmark.node.Image
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import uniffi.djhx_memo_core.LocalPreviewNode

class AttachmentPositionTest {
    @Test fun photoConfirmationRequiresTheDisplayedShotAndAnUnlockedEditor() {
        val reviewed = ImageSource.Capture(byteArrayOf(1))
        val retake = ImageSource.Capture(reviewed.jpeg.copyOf())
        val busy = photoWaitMessage(busy = true, updateLocked = false)
        val locked = photoWaitMessage(busy = false, updateLocked = true)
        assertEquals(R.string.camera_wait_busy, busy)
        assertEquals(R.string.camera_wait_update, locked)
        assertEquals(locked, photoWaitMessage(busy = true, updateLocked = true))
        assertEquals(false, reviewed.canConfirm(reviewed, busy))
        assertEquals(false, reviewed.canConfirm(reviewed, locked))
        val ready = photoWaitMessage(busy = false, updateLocked = false)
        assertNull(ready)
        assertEquals(false, reviewed.canConfirm(null, ready))
        assertEquals(false, reviewed.canConfirm(retake, ready))
        assertEquals(true, retake.canConfirm(retake, ready))
    }

    @Test fun viewerDefersUnrelatedTransfersUntilDismissal() {
        val node = LocalPreviewNode(0u, 12u, "example", 23u, 14u, null)
        val pages = PreviewPages(listOf(node), "4")
        assertEquals(false, pages.needsRefresh("4"))
        pages.open(node, true)
        assertEquals(false, pages.needsRefresh("5"))
        assertEquals(node, pages.opened)
        pages.opened = null
        assertEquals(true, pages.needsRefresh("5"))
    }

    @Test fun viewerOwnerIncludesSessionAndNoteGeneration() {
        val owner = PreviewOwner("profile", "note", "1", "2", null)
        assertEquals(false, owner == owner.copy(selectionRevision = "3"))
        assertEquals(false, owner == owner.copy(generation = "2"))
        assertEquals(false, owner == owner.copy(session = "new"))
    }

    @Test fun selectionDoesNotSplitUtf16SurrogatePair() {
        val text = "中😀文"
        assertEquals(3, imageByteOffset(text, 1))
        assertNull(imageByteOffset(text, 2))
        assertEquals(7, imageByteOffset(text, 3))
        assertNull(imageByteOffset(text, 5))
    }

    @Test fun commonmarkPositionsDistinguishRepeatedImageNodesWithCrLfAndEmoji() {
        val digest = "a".repeat(64)
        val image = "![中文\r\n标签][img]"
        val source = "😀 $image\r\n\r\n`$image`\r\n\r\n$image\r\n\r\n[img]: djhx&#58;attachment/sha256/$digest"
        val tree = MarkdownSafety.parse(source, includeInlinePositions = true)
        val first = tree.firstChild.lastChild as Image
        val second = tree.firstChild.next.next.firstChild as Image
        assertEquals(source.indexOf(image).let { it to it + image.length }, imageOccurrence(first, source))
        assertEquals(source.lastIndexOf(image).let { it to it + image.length }, imageOccurrence(second, source))
    }
}
