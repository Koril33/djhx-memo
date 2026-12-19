package app.djhx.memo

import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import org.commonmark.node.Document
import org.commonmark.node.Paragraph

private val divider = Regex("""\|\s*-{3,}\s*\|\s*-{3,}\s*\|""")

/** Strict toolbar subset only. Never reinterpret inline nodes, HTML or nested blocks as data. */
internal fun tableRows(block: Paragraph, lines: List<String>): List<List<String>>? {
    val spans = block.sourceSpans
    if (block.parent !is Document || spans.size !in 3..256) return null
    val separator = lines.getOrNull(spans[1].lineIndex) ?: return null
    if (!divider.matches(separator.trim())) return null
    return spans.mapNotNull { span ->
        val line = lines.getOrNull(span.lineIndex)?.trim().orEmpty()
        val bounded = line.length <= 4096 && line.startsWith('|') && line.endsWith('|')
        if (!bounded || line.any { it in "\\`[]<>*_~" } || line.count { it == '|' } != 3) return null
        if (span.lineIndex == spans[1].lineIndex) null else line.drop(1).dropLast(1).split('|').map(String::trim)
    }
}

@Composable
internal fun SimpleTable(rows: List<List<String>>) {
    val colors = MaterialTheme.colorScheme
    Column(Modifier.horizontalScroll(rememberScrollState())) {
        rows.forEachIndexed { index, cells ->
            Row(Modifier.background(if (index == 0) colors.surfaceContainer else colors.surface)) {
                cells.forEach {
                    Text(
                        it,
                        Modifier.width(172.dp).padding(10.dp),
                        style = LocalMarkdownStyle.current.body,
                        fontWeight = if (index == 0) FontWeight.Bold else FontWeight.Normal
                    )
                }
            }
            HorizontalDivider(Modifier.width(344.dp), color = colors.outlineVariant)
        }
    }
}
