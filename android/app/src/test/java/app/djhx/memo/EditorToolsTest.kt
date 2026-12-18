package app.djhx.memo

import org.commonmark.node.Paragraph
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class EditorToolsTest {
    @Test fun firstPhysicalLineOnlyStylesPlainText() {
        assertEquals(4, firstLineLength("示例🙂\nother"))
        for (value in listOf("", "   ", "\nsecond", "![a](url)", "## title", "1. list", "```", "- [ ] task", "> quote")) {
            assertEquals(value, 0, firstLineLength(value))
        }
    }

    @Test fun togglesPreserveSelectionAndUnicode() {
        for (tool in listOf(FormatTool.BOLD, FormatTool.ITALIC, FormatTool.STRIKE, FormatTool.CODE)) {
            val source = "a🙂文字!"
            val edit = checkNotNull(markdownEdit(source, 1, 5, tool))
            val wrapped = edit.apply(source)
            assertEquals("🙂文字", wrapped.substring(edit.selectFrom, edit.selectTo))
            assertEquals(source, markdownEdit(wrapped, edit.selectFrom, edit.selectTo, tool)?.apply(wrapped))
            assertNull(markdownEdit(source, 2, 5, tool))
        }
    }

    @Test fun allLevelsAndListsHonorExclusiveEnd() {
        val source = "  - [ ] a\n  - b\nc"
        for (level in 0..6) {
            val plan = checkNotNull(markdownEdit(source, 0, source.lastIndex, FormatTool.TITLE, level))
            val marker = if (level == 0) "" else "#".repeat(level) + " "
            assertEquals("  " + marker + "a\n  " + marker + "b\nc", plan.apply(source))
        }
        assertEquals("  1. a\n  2. b\nc", markdownEdit(source, 0, source.lastIndex, FormatTool.NUMBER)?.apply(source))
        assertEquals(
            "  - [ ] a\n  - [ ] b\nc",
            markdownEdit(source, 0, source.lastIndex, FormatTool.TASK)?.apply(source)
        )
    }

    @Test fun protectedContextsAndUnsafeChangesAreInert() {
        assertNull(markdownEdit("```\nline\n```", 5, 6, FormatTool.ITALIC))
        assertNull(markdownEdit("one\ntwo", 1, 6, FormatTool.BOLD))
        assertNull(markdownEdit("body", 1, 1, FormatTool.TABLE))
        assertNull(markdownEdit("a".repeat(1024 * 1024), 0, 0, FormatTool.QUOTE))
        assertNull(markdownEdit("![](https://example.invalid)", 0, 2, FormatTool.BOLD))
        val source = "first\n\nsecond"
        val edit = checkNotNull(markdownEdit(source, 6, 6, FormatTool.TABLE, cell = "列名"))
        assertEquals("列名", edit.apply(source).substring(edit.selectFrom, edit.selectTo))
        assertTrue(edit.apply(source).endsWith("\n\nsecond"))
    }

    @Test fun simpleTableUsesBothParserPathsWithoutTouchingAttachments() {
        for (inline in listOf(true, false)) {
            fun parse(last: String): List<List<String>>? {
                val source = "| a | b |\n| --- | --- |\n| c | $last |"
                return tableRows(MarkdownSafety.parse(source, inline).firstChild as Paragraph, source.lines())
            }
            assertEquals(listOf(listOf("a", "b"), listOf("c", "甲")), parse("甲"))
            for (rich in listOf("a\\|b", "`code`", "<b>", "![](image)", "[external](https://example.invalid)")) {
                assertNull(parse(rich))
            }
        }
    }

    @Test fun incomingEditsOnlyReplaceFrozenSelectionAndBudgetEntireCandidate() {
        val initial = "笔记🙂选中尾"
        val edit = sharedEdit(initial, ImageSelection(4, 6), "图", append = false, withImages = true)
        assertEquals("笔记🙂\n\n图尾", edit.body)
        assertEquals("笔记🙂\n\n图".toByteArray().size, edit.start)
        assertEquals(edit.start, edit.end)
        val append = sharedEdit("a\n", ImageSelection(2, 2), "b", append = true, withImages = false)
        assertEquals("a\n\nb", append.body)
        val plain = sharedEdit("abc", ImageSelection(1, 2), "甲", append = false, withImages = false)
        assertEquals("a甲c", plain.body)
        assertTrue(runCatching { sharedEdit(initial, ImageSelection(3, 4), "x", false, true) }.isFailure)
        assertTrue(
            runCatching { sharedEdit("a".repeat(1024 * 1024), ImageSelection(0, 0), "甲", true, false) }.isFailure
        )
    }

    @Test fun localImageCannotBeMistakenForBlockedExternalSource() {
        val labels = ImageLabels("local", "invalid", "external")
        val base = "djhx:attachment/sha256/" + "a".repeat(64)
        assertEquals("local", labels.label("$base?h=48&w=96"))
        assertEquals("invalid", labels.label(base + "a"))
        assertEquals("invalid", labels.label("file:///invalid"))
        assertEquals("external", labels.label("https://example.invalid"))
    }

    @Test fun visibleSmallPicturesCannotStarveBehindFourResidentItems() {
        val budget = 4 * previewUnits(640 * 640 * 4)
        assertTrue(10 * previewUnits(180 * 120 * 4) <= budget)
        assertEquals(256, budget)
        assertEquals(1, previewUnits(0))
        assertEquals(budget, previewUnits(Int.MAX_VALUE))
    }
}
