package app.djhx.memo

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class ImageInsertionTest {
    @Test fun replacementIsOneUnicodeSafeEditAtTheFrozenSelection() {
        val before = "前🙂替换后"
        val inserted = "\n\n![](A)\n\n![](B)\n\n"
        val after = "前🙂${inserted}后"
        val image = ImageInsertion(before, after, ImageSelection(3, 5))
        assertEquals(inserted, image.replacement(before, after))
        assertEquals(after.length - 1, image.cursor)
        assertNull(image.replacement(before + "!", after))
        assertNull(image.replacement(before, after + "!"))
    }

    @Test fun adjacentBlankLinesStayOutsideTheUndoRange() {
        val before = "A\n\n\n\nB"
        val inserted = "![](A)\n\n![](B)"
        val after = "A\n\n${inserted}\n\nB"
        val change = ImageInsertion(before, after, ImageSelection(3, 3))
        assertEquals(inserted, change.replacement(before, after))
        assertEquals(3 + inserted.length, change.cursor)
    }

    @Test fun aRemoteRefreshCannotBeMisrepresentedAsAnImageInsertion() {
        val selection = ImageSelection(1, 2)
        val changed = "a![](A)X"
        assertNull(ImageInsertion("abc", changed, selection).replacement("abc", changed))
        val draft = ImageInsertion("", "![](A)", ImageSelection(0, 0))
        assertEquals("![](A)", draft.replacement("", "![](A)"))
        assertEquals(6, draft.cursor)
    }
}
