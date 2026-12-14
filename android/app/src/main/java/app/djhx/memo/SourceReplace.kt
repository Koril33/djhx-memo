package app.djhx.memo

import java.util.regex.Matcher
import java.util.regex.Pattern
import java.util.regex.PatternSyntaxException

/** Match within the current source document only, using UTF-16 editor offsets. */
internal data class FindOptions(
    val matchCase: Boolean = false,
    val whole: Boolean = false,
    val regex: Boolean = false
) {
    fun pattern(query: String): Pattern? {
        val term = if (regex) query else Pattern.quote(query)
        val word = "[\\p{L}\\p{N}_]"
        val source = if (whole) "(?<!$word)(?:$term)(?!$word)" else term
        val flags = if (matchCase) 0 else Pattern.CASE_INSENSITIVE or Pattern.UNICODE_CASE
        return try {
            Pattern.compile(source, flags or Pattern.MULTILINE)
        } catch (_: PatternSyntaxException) {
            null
        }
    }
}

internal fun sourceHits(content: String, query: String, options: FindOptions): List<IntRange>? {
    if (query.isEmpty()) return emptyList()
    if (options == FindOptions()) return findLiteralMatches(content, query)
    val matcher = options.pattern(query)?.matcher(content) ?: return null
    return buildList {
        while (matcher.find()) {
            if (matcher.start() < matcher.end()) add(matcher.start() until matcher.end())
        }
    }
}

internal data class ReplaceEdit(val start: Int, val end: Int, val inserted: String)

private val capture = Regex("""\$([$&]|[1-9]\d?)""")

private fun expandGroups(value: String, matcher: Matcher): String = capture.replace(value) {
    when (val key = it.groupValues[1]) {
        "$" -> "$"
        "&" -> matcher.group()
        else -> if (key.toInt() <= matcher.groupCount()) matcher.group(key.toInt()).orEmpty() else it.value
    }
}

/** Single contiguous Editable.replace for one native undo step. A null result
 * rejects the complete edit before touching the buffer or the save queue. */
internal fun planReplace(
    source: String,
    query: String,
    options: FindOptions,
    ranges: List<IntRange>,
    value: String
): ReplaceEdit? {
    if (ranges.isEmpty()) return null
    val start = ranges.first().first
    val limit = 1024 * 1024
    val pattern = if (options.regex) options.pattern(query)?.matcher(source) else null
    val output = StringBuilder()
    var end = start
    for (range in ranges) {
        output.append(source, end, range.first)
        if (pattern == null) {
            output.append(value)
        } else {
            if (!pattern.find(range.first) || pattern.start() != range.first || pattern.end() != range.last + 1) return null
            output.append(expandGroups(value, pattern))
        }
        if (output.length > limit) return null
        end = range.last + 1
    }
    val result = output.toString()
    val next = source.replaceRange(start, end, result)
    return if (next.toByteArray().size <= limit) ReplaceEdit(start, end, result) else null
}
