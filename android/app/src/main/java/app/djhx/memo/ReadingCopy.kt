package app.djhx.memo

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Rect
import android.graphics.Typeface
import android.graphics.pdf.PdfDocument
import android.text.SpannableString
import android.text.Spanned
import android.text.StaticLayout
import android.text.TextPaint
import android.text.style.StyleSpan
import android.text.style.TypefaceSpan
import kotlinx.coroutines.ensureActive
import org.commonmark.node.Block
import org.commonmark.node.Code
import org.commonmark.node.Emphasis
import org.commonmark.node.FencedCodeBlock
import org.commonmark.node.HardLineBreak
import org.commonmark.node.Heading
import org.commonmark.node.HtmlBlock
import org.commonmark.node.HtmlInline
import org.commonmark.node.Image
import org.commonmark.node.IndentedCodeBlock
import org.commonmark.node.ListItem
import org.commonmark.node.Node
import org.commonmark.node.OrderedList
import org.commonmark.node.Paragraph
import org.commonmark.node.SoftLineBreak
import org.commonmark.node.StrongEmphasis
import org.commonmark.node.Text
import org.commonmark.node.ThematicBreak
import java.io.File
import java.util.zip.ZipFile
import kotlin.coroutines.coroutineContext

internal enum class ReadingStyle { BOLD, ITALIC, CODE }
internal data class ReadingRange(val start: Int, val end: Int, val style: ReadingStyle)
internal data class ReadingPart(
    val text: String,
    val picture: String? = null,
    val heading: Boolean = false,
    val marks: List<ReadingRange> = emptyList()
) {
    fun styled(start: Int, end: Int): CharSequence {
        val value = SpannableString(text.substring(start, end))
        for (mark in marks) {
            val from = maxOf(mark.start, start)
            val to = minOf(mark.end, end)
            if (from >= to) continue
            val span = when (mark.style) {
                ReadingStyle.BOLD -> StyleSpan(Typeface.BOLD)
                ReadingStyle.ITALIC -> StyleSpan(Typeface.ITALIC)
                ReadingStyle.CODE -> TypefaceSpan("monospace")
            }
            value.setSpan(span, from - start, to - start, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
        }
        return value
    }
}

/** Only the archive supplied by core can provide bytes. Never fetch a destination. */
internal fun readingParts(source: String, imageLabel: String): List<ReadingPart> =
    ReadingPartsBuilder(source, imageLabel).build()

private class ReadingPartsBuilder(private val source: String, private val imageLabel: String) {
    private val rows = mutableListOf<ReadingPart>()
    private val line = StringBuilder()
    private var heading = false
    private val marks = mutableListOf<ReadingRange>()
    private val lines = source.lines()

    private fun literal(value: String, node: Node) {
        val start = line.length
        line.append(value)
        var current: Node? = node
        while (current != null) {
            val style = when (current) {
                is StrongEmphasis -> ReadingStyle.BOLD
                is Emphasis -> ReadingStyle.ITALIC
                is Code, is FencedCodeBlock, is IndentedCodeBlock -> ReadingStyle.CODE
                else -> null
            }
            if (style != null) marks += ReadingRange(start, line.length, style)
            current = current.parent
        }
    }

    private fun flush() {
        if (line.isNotEmpty()) rows += ReadingPart(line.toString(), heading = heading, marks = marks.toList())
        marks.clear()
        line.clear()
    }

    private fun visit(node: Node, depth: Int) {
        require(depth < 128)
        when (node) {
            is Paragraph -> tableRows(node, lines)?.let { cells ->
                flush()
                cells.forEachIndexed { index, fields ->
                    val text = fields.joinToString("  |  ")
                    val header = if (index == 0) {
                        listOf(
                            ReadingRange(0, text.length, ReadingStyle.BOLD)
                        )
                    } else {
                        emptyList()
                    }
                    rows += ReadingPart(text, marks = header)
                }
                return
            }
            is Heading -> heading = true
            is Text -> literal(node.literal, node)
            is Code -> literal(node.literal, node)
            is HtmlBlock -> line.append(node.literal)
            is HtmlInline -> line.append(node.literal)
            is FencedCodeBlock -> literal(node.literal.removeSuffix("\n"), node)
            is IndentedCodeBlock -> literal(node.literal.removeSuffix("\n"), node)
            is ThematicBreak -> line.append("────────")
            is ListItem -> if (node.parent !is OrderedList) line.append("• ")
            is HardLineBreak, is SoftLineBreak -> line.append('\n')
            is Image -> return picture(node)
        }
        visitChildren(node, depth)
        if (node is Block) flush()
        if (node is Heading) heading = false
    }

    private fun visitChildren(node: Node, depth: Int) {
        var child = node.firstChild
        var number = (node as? OrderedList)?.markerStartNumber ?: 1
        while (child != null) {
            if (node is OrderedList && child is ListItem) line.append(number++).append(". ")
            visit(child, depth + 1)
            child = child.next
        }
    }

    private fun picture(node: Image) {
        val ref = localImageDigest(node.destination)
        val alt = (node.firstChild as? Text)?.literal?.ifBlank { null } ?: imageLabel
        if (ref == null) {
            line.append(alt)
        } else {
            flush()
            rows += ReadingPart(alt, ref)
        }
    }

    fun build(): List<ReadingPart> {
        visit(MarkdownSafety.parse(source), 0)
        flush()
        return rows
    }
}

/** One bounded bitmap per page. PDF pages draw text directly with Android's native fonts. */
internal class ReadingCopy(private val folder: File, pdf: Boolean, dark: Boolean) {
    private val paper = if (dark && !pdf) Color.rgb(31, 36, 33) else Color.WHITE
    private val document = if (pdf) PdfDocument() else null
    private val height = if (pdf) 842 else 1950
    private var page: PdfDocument.Page? = null
    private var image: Bitmap? = null
    private val results = mutableListOf<File>()
    private val margin = 36
    private val width = 595 - margin * 2
    private var y = margin
    private var number = 0
    private lateinit var canvas: Canvas
    private var total = 0L

    private fun begin() {
        check(++number <= if (document == null) 24 else 160)
        if (document == null) {
            val bitmap = Bitmap.createBitmap(1190, height * 2, Bitmap.Config.ARGB_8888)
            image = bitmap
            canvas = Canvas(bitmap).apply { scale(2f, 2f) }
        } else {
            val next = document.startPage(PdfDocument.PageInfo.Builder(595, height, number).create())
            page = next
            canvas = next.canvas
        }
        canvas.drawColor(paper)
        y = margin
    }

    private fun finish(last: Boolean = false) {
        page?.let { document?.finishPage(it) }
        page = null
        image?.let { bitmap ->
            val result = File(folder, "note-" + number.toString().padStart(3, '0') + ".png")
            val output = if (last && y + margin < height) {
                Bitmap.createBitmap(bitmap, 0, 0, bitmap.width, (y + margin) * 2)
            } else {
                bitmap
            }
            try {
                result.outputStream().use { check(output.compress(Bitmap.CompressFormat.PNG, 100, it)) }
            } finally {
                if (output !== bitmap) output.recycle()
            }
            total += result.length()
            check(total <= 128L * 1024 * 1024)
            results += result
            bitmap.recycle()
        }
        image = null
    }

    private suspend fun text(row: ReadingPart) {
        val paint = TextPaint(Paint.ANTI_ALIAS_FLAG).apply {
            color = if (paper == Color.WHITE) Color.rgb(30, 42, 37) else Color.WHITE
            textSize = if (row.heading) 20f else 13f
            isFakeBoldText = row.heading
        }
        var start = 0
        while (start < row.text.length) {
            coroutineContext.ensureActive()
            var end = minOf(row.text.length, start + 8192)
            if (row.text[end - 1].isHighSurrogate() && end < row.text.length) end--
            val layout = StaticLayout.Builder.obtain(row.styled(start, end), 0, end - start, paint, width)
                .setIncludePad(false).setLineSpacing(4f, 1f).build()
            drawLines(layout, row.heading)
            start = end
        }
        y += 9
    }

    private fun drawLines(layout: StaticLayout, heading: Boolean) {
        var first = 0
        while (first < layout.lineCount) {
            val top = layout.getLineTop(first)
            val limit = height - margin - y
            if (layout.getLineBottom(first) - top + (if (heading) 32 else 0) > limit) {
                finish()
                begin()
                continue
            }
            var last = first
            while (last + 1 < layout.lineCount && layout.getLineBottom(last + 1) - top <= limit) last++
            val lines = layout.getLineBottom(last) - top
            canvas.save()
            canvas.clipRect(margin, y, margin + width, y + lines)
            canvas.translate(margin.toFloat(), (y - top).toFloat())
            layout.draw(canvas)
            canvas.restore()
            y += lines
            first = last + 1
        }
    }

    private suspend fun picture(archive: ZipFile, digest: String) {
        val entry = archive.getEntry("attachments/$digest.jpg") ?: archive.getEntry("attachments/$digest.png")
        checkNotNull(entry)
        val bitmap = checkNotNull(archive.getInputStream(entry).use { BitmapFactory.decodeStream(it) })
        try {
            val scale = minOf(1f, width.toFloat() / bitmap.width)
            val outputWidth = maxOf(1, (bitmap.width * scale).toInt())
            var from = 0
            while (from < bitmap.height) {
                coroutineContext.ensureActive()
                val remaining = height - margin - y
                val left = bitmap.height - from
                if (remaining < 32 || (left * scale > remaining && left * scale <= height - 2 * margin)) {
                    finish()
                    begin()
                    continue
                }
                val count = minOf(left, (remaining / scale).toInt())
                val h = maxOf(1, (count * scale).toInt())
                val dest = Rect(margin, y, margin + outputWidth, y + h)
                canvas.drawBitmap(
                    bitmap,
                    Rect(0, from, bitmap.width, from + count),
                    dest,
                    Paint(Paint.FILTER_BITMAP_FLAG)
                )
                y += h
                from += count
            }
            y += 10
        } finally {
            bitmap.recycle()
        }
    }

    suspend fun render(rows: List<ReadingPart>, archive: ZipFile?): List<File> {
        try {
            begin()
            for (row in rows) {
                coroutineContext.ensureActive()
                if (row.picture == null) text(row) else picture(checkNotNull(archive), row.picture)
            }
            finish(last = true)
            document?.let { pdf ->
                val output = File(folder, "note.pdf")
                output.outputStream().use(pdf::writeTo)
                preservePdfIdeographs(output, rows.filter { it.picture == null }.joinToString("\n") { it.text })
                check(output.length() <= 128L * 1024 * 1024)
                results += output
            }
            return results
        } finally {
            image?.recycle()
            page?.let { document?.finishPage(it) }
            document?.close()
        }
    }
}
