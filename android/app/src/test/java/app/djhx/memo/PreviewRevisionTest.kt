package app.djhx.memo

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import kotlin.math.abs

class PreviewRevisionTest {
    @Test fun previewScalesPortraitForPhysicalColumnWidth() {
        val target = previewSize(922, 2048, 660, 5 * 1024 * 1024)
        assertEquals(660, target.width)
        assertTrue(abs(target.height - 1466) <= 1)
        assertEquals(PreviewSize(180, 120), previewSize(180, 120, 660, 200000))
        assertEquals(PreviewSize(660, 330), previewSize(2048, 1024, 660, 2000000))
    }

    @Test fun previewNeverRequestsPixelsOutsideTheSlotBudgetOrSource() {
        for (width in listOf(1, 18, 180, 512, 922, 2048)) {
            for (height in listOf(1, 63, 1500, 2048)) {
                for (units in listOf(1, 3, 40, 128, 256)) {
                    val bytes = units * 25600
                    val target = previewSize(width, height, 1016, bytes)
                    assertTrue(target.width in 1..minOf(1016, width))
                    assertTrue(target.height in 1..height)
                    assertTrue(target.width * target.height * 4 <= bytes)
                }
            }
        }
    }

    @Test fun onlyMateriallyDegradedImagesCanRequestASecondDecode() {
        val first = previewSize(922, 2048, 660, previewBudget(256))
        val remaining = 256 - previewUnits(first.width * first.height * 4)
        val second = previewSize(922, 2048, 660, previewBudget(remaining))
        assertTrue(canSharpenPreview(922, 2048, 660, second.width))
        assertFalse(canSharpenPreview(922, 2048, 660, first.width))
        assertFalse(canSharpenPreview(922, 2048, 660, 640))
        assertFalse(canSharpenPreview(175, 98, 660, 175))
        assertFalse(canSharpenPreview(0, 0, 660, 175))
    }

    @Test fun pendingSnapshotFollowsOnlyItsOwnLocalReceipt() {
        val pending = NoteCopySnapshot("text", "local", "item", "1", Any(), 8)
        val receipt = LocalEditReceipt(7, 8, "item", "2")
        assertTrue(pending.matches(7, receipt, "item", "2"))
        assertTrue(pending.matches(7, null, "item", "1"))
        assertFalse(pending.matches(7, null, "item", "2"))
        assertFalse(pending.matches(7, receipt, "item", "3"))
        assertFalse(pending.matches(7, receipt.copy(revision = 9), "item", "2"))
        assertFalse(pending.matches(8, receipt, "item", "2"))
        assertFalse(pending.matches(7, receipt.copy(id = "new"), "new", "2"))
        val saved = NoteCopySnapshot("text", "local", "item", "1", Any())
        assertFalse(saved.matches(7, receipt, "item", "2"))
        val draft = NoteCopySnapshot("text", "local", null, null, Any(), 8)
        assertTrue(draft.matches(7, receipt, "item", "2"))
    }

    @Test fun selectedAppearanceOverridesTheApplicationInBothDirections() {
        val png = CopyPreferences(kind = NoteCopyKind.PNG)
        assertTrue(png.dark(true))
        assertFalse(png.dark(false))
        assertTrue(png.copy(appearance = CopyAppearance.DARK).dark(false))
        assertFalse(png.copy(appearance = CopyAppearance.LIGHT).dark(true))
        assertEquals("", png.footer())
        assertEquals("DJHX MEMO", png.copy(brand = true).footer())
        assertEquals("", png.copy(kind = NoteCopyKind.PDF, brand = true, date = true).footer())
    }

    @Test fun outlineUsesTheActualTreeEvenWhenLevelsSkip() {
        val headings = listOf(2, 5, 6, 3, 4, 2, 1).mapIndexed { line, level -> OutlineHeading(level, "Same", line) }
        val open = outlineRows(headings, emptySet())
        assertEquals(listOf(0, 1, 2, 1, 2, 0, 0), open.map { it.depth })
        assertEquals(listOf(0, 1, 3), open.filter { it.parent }.map { it.heading.line })
        assertEquals(listOf(0, 5, 6), outlineRows(headings, setOf(0, 1)).map { it.heading.line })
        assertEquals(listOf(0, 1, 3, 4, 5, 6), outlineRows(headings, setOf(1)).map { it.heading.line })
        assertTrue(outlineRows(emptyList(), emptySet()).isEmpty())
    }
}
