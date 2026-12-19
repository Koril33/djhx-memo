package app.djhx.memo

import org.junit.Assert.assertEquals
import org.junit.Test

class PdfAliasesTest {
    private val map = "begincmap\n2 beginbfchar\n<A1> <2F42>\n<1A02> <2F04>\nendbfchar\nendcmap"

    @Test fun onlyResolvesAliasesActuallyUsedByTheSource() {
        assertEquals(map.replace("2F42", "6587"), PdfAliases("中文").fix(map))
        assertEquals(map.replace("2F04", "4E59"), PdfAliases("甲乙").fix(map))
        assertEquals(map, PdfAliases("⽂ ⼄").fix(map))
        assertEquals(map, PdfAliases("文⽂ 乙⼄").fix(map))
    }

    @Test fun doesNotRewriteGlyphIdsRangesOrForeignCodepoints() {
        val original = "1 beginbfchar\n<2F42> <0041>\nendbfchar\n1 beginbfrange\n<00> <FF> <2F42>\nendbfrange"
        assertEquals(original, PdfAliases("中文").fix(original))
    }
}
