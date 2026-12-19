package app.djhx.memo

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ReadingCopyTest {
    @Test fun preservesOccurrencesWithoutExposingDestinations() {
        val digest = "f".repeat(64)
        val picture = "(djhx:attachment/sha256/$digest?w=12&h=23)"
        val rows = readingParts(
            "# Example\n\n![一]$picture ![]$picture\n\n![外部](https://image.invalid/pic) [Link](https://example.org)",
            "Image"
        )
        assertTrue(rows.first().heading)
        assertEquals(listOf(digest, digest), rows.mapNotNull { it.picture })
        assertEquals(listOf("一", "Image"), rows.filter { it.picture != null }.map { it.text })
        val text = rows.joinToString("\n") { it.text }
        assertTrue(text.contains("外部 Link"))
        assertFalse(text.contains("https:") || text.contains(digest))
    }

    @Test fun keepsStyledRangesSeparateFromTextAndRendersTables() {
        val rows = readingParts("**bold** *italic* `code`\n\n| A | B |\n| --- | --- |\n| 1 | 2 |", "Image")
        assertEquals("bold italic code", rows.first().text)
        assertEquals(ReadingStyle.entries.toSet(), rows.first().marks.map { it.style }.toSet())
        assertEquals("A  |  B", rows[1].text)
        assertEquals(ReadingStyle.BOLD, rows[1].marks.single().style)
        assertEquals("1  |  2", rows[2].text)
    }

    @Test fun preservesOrderedAndTaskListsAndLiteralCode() {
        val input = "4. 四\n5. 五\n\n- [x] done\n- [ ] todo\n\n```txt\n**one**\ntwo\n```"
        val text = readingParts(input, "Image").joinToString("\n") { it.text }
        listOf("4. 四", "5. 五", "[x] done", "[ ] todo", "**one**\ntwo").forEach {
            assertTrue(it, text.contains(it))
        }
    }
}
