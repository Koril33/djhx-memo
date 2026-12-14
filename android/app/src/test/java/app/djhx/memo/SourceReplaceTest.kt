package app.djhx.memo

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class SourceReplaceTest {
    @Test fun regexGroupsUseOriginalSnapshot() {
        val opts = FindOptions(whole = true, regex = true)
        val query = "a(\\d)"
        val source = "A1 a2 aa3"
        val hits = sourceHits(source, query, opts).orEmpty()
        assertEquals(listOf(0..1, 3..4), hits)
        assertEquals(ReplaceEdit(0, 5, "1! 2!"), planReplace(source, query, opts, hits, "$1!"))
        assertNull(sourceHits(source, "[", opts))
    }

    @Test fun literalAndSizeLimit() {
        val opts = FindOptions(matchCase = true)
        val hits = sourceHits("中中Abab", "Ab", opts).orEmpty()
        assertEquals(listOf(2..3), hits)
        assertEquals(ReplaceEdit(2, 4, "$1"), planReplace("中中Abab", "Ab", opts, hits, "$1"))
        assertEquals(ReplaceEdit(2, 4, ""), planReplace("中中Abab", "Ab", opts, hits, ""))
        assertNull(planReplace("中中Abab", "Ab", opts, hits, "中".repeat(350000)))
    }
}
