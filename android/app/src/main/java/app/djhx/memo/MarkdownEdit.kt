package app.djhx.memo

/** A formatting command produces one native replacement, including its final selection. */
internal enum class FormatTool(val glyph: String, val label: Int, val marker: String = "") {
    TITLE("H", R.string.tool_heading),
    TASK("☑", R.string.tool_task, "- [ ] "),
    BOLD("B", R.string.tool_bold, "**"),
    ITALIC("I", R.string.tool_italic, "_"),
    BULLET("•", R.string.tool_bullet, "- "),
    NUMBER("1.", R.string.tool_number, "1. "),
    LINK("↗", R.string.tool_link),
    CODE("<>", R.string.tool_inline, "`"),
    QUOTE("❯", R.string.tool_quote, "> "),
    STRIKE("S", R.string.tool_strike, "~~"),
    BLOCK("{ }", R.string.tool_block),
    RULE("―", R.string.tool_rule),
    TABLE("▦", R.string.tool_table),
}

internal data class MarkupChange(
    val start: Int,
    val end: Int,
    val replacement: String,
    val selectFrom: Int,
    val selectTo: Int = selectFrom,
) {
    fun apply(source: String): String = source.replaceRange(start, end, replacement)
}

private val lineMarker = Regex("""^(?:#{1,6}|[-*+]\s+\[[ xX]]|[-+*>]|\d{1,9}[.)])[ \t]+""")
private val unsafeBlock = Regex("""(?m)^[ \t]*(?:```|~~~|\|)|!\[|djhx:attachment/""")
private val richFirstLine = Regex("""^(?:[#*>`~|_+=!\[\-]|\d{1,9}[.)]\s)|^(?: {4}|\t)""")

/** Style just plain first lines. The list title still comes from the canonical projection. */
internal fun firstLineLength(text: CharSequence): Int {
    val end = text.indexOf('\n').let { if (it < 0) text.length else it }
    val first = text.subSequence(0, end).toString()
    if (first.contains("![") || first.startsWith("    ") || first.startsWith('\t')) return 0
    return if (first.isBlank() || richFirstLine.containsMatchIn(first.trimStart())) 0 else end
}

internal fun markdownEdit(
    source: String,
    from: Int,
    to: Int,
    tool: FormatTool,
    heading: Int = 1,
    cell: String = "",
): MarkupChange? {
    if (from > to || imageByteOffset(source, from) == null || imageByteOffset(source, to) == null) return null
    val start = source.lastIndexOf('\n', from - 1) + 1
    val last = if (to > from && source[to - 1] == '\n') to - 1 else to
    val end = source.indexOf('\n', last).let { if (it < 0) source.length else it }
    val lines = source.substring(start, end)
    if (insideFencedCode(source, start) || unsafeBlock.containsMatchIn(lines)) return null
    val edit = when (tool) {
        FormatTool.BOLD, FormatTool.ITALIC, FormatTool.CODE, FormatTool.STRIKE, FormatTool.LINK ->
            inlineEdit(source, from, to, tool)
        FormatTool.TABLE, FormatTool.RULE -> if (lines.isEmpty() && from == to) {
            val prefix = if (start > 0 && !source.substring(0, start).endsWith("\n\n")) "\n" else ""
            val suffix = if (end < source.length && !source.startsWith("\n\n", end)) "\n" else ""
            val header = start + prefix.length + 2
            if (tool == FormatTool.TABLE) {
                MarkupChange(
                    start,
                    end,
                    "$prefix| $cell | $cell |\n| --- | --- |\n|   |   |$suffix",
                    header,
                    header + cell.length
                )
            } else {
                MarkupChange(start, end, "$prefix---\n$suffix", header + 2)
            }
        } else {
            null
        }
        FormatTool.BLOCK -> MarkupChange(start, end, "```\n$lines\n```", from + 4, last + 4)
        else -> lineEdit(lines, start, end, from, last, tool, heading)
    }
    return edit?.takeIf { it.apply(source).toByteArray().size <= 1024 * 1024 }
}

private fun inlineEdit(source: String, from: Int, to: Int, tool: FormatTool): MarkupChange? {
    val selected = source.substring(from, to)
    if ('\n' in selected || (tool == FormatTool.CODE && '`' in selected)) return null
    if (tool == FormatTool.LINK) {
        val position = from + selected.length + 3
        return MarkupChange(from, to, "[$selected](https://)", position, position + 8)
    }
    val marker = tool.marker
    val left = from - marker.length
    val right = to + marker.length
    return when {
        left >= 0 && source.startsWith(marker, left) && source.startsWith(marker, to) ->
            MarkupChange(left, right, selected, left, left + selected.length)
        selected.length >= 2 * marker.length && selected.startsWith(marker) && selected.endsWith(marker) ->
            MarkupChange(from, to, selected.removeSurrounding(marker), from, to - 2 * marker.length)
        else -> MarkupChange(from, to, marker + selected + marker, from + marker.length, to + marker.length)
    }
}

private fun lineEdit(lines: String, start: Int, end: Int, from: Int, to: Int, tool: FormatTool, heading: Int): MarkupChange {
    val marker = if (tool == FormatTool.TITLE && heading > 0) "#".repeat(heading.coerceAtMost(6)) + " " else tool.marker
    val items = lines.lines()
    val remove = items.all { line ->
        val current = lineMarker.find(line.trimStart())?.value.orEmpty()
        when (tool) {
            FormatTool.TASK -> current.contains('[')
            FormatTool.NUMBER -> current.firstOrNull()?.isDigit() == true
            else -> current == marker
        }
    }
    var index = 0
    val replacement = items.joinToString("\n") { line ->
        val body = line.trimStart(' ', '\t')
        val indent = line.substring(0, line.length - body.length)
        val prefix = when {
            remove -> ""
            tool == FormatTool.NUMBER -> "${++index}. "
            else -> marker
        }
        indent + prefix + body.replaceFirst(lineMarker, "")
    }
    val caret = (from + replacement.length - lines.length).coerceIn(start, start + replacement.length)
    return if (from == to) {
        MarkupChange(start, end, replacement, caret)
    } else {
        MarkupChange(start, end, replacement, start, start + replacement.length)
    }
}
