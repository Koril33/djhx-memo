package app.djhx.memo

import org.commonmark.node.Image
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class AttachmentPositionTest {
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
