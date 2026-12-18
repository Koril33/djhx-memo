package app.djhx.memo

import java.io.ByteArrayOutputStream
import java.io.File
import java.io.RandomAccessFile
import java.text.Normalizer
import java.util.Locale
import java.util.zip.InflaterInputStream

// Some Android fonts map the same glyph to both a normal ideograph and a Kangxi radical.
// Skia can pick the first code point for ToUnicode. Change only unambiguous single-glyph
// mappings supported by the actual rendered text, never the note, a glyph, or a font program.
internal class PdfAliases(source: String) {
    private val replacements = buildMap {
        val present = BooleanArray(65536)
        for (char in source) present[char.code] = true
        for (radical in '\u2F00'..'\u2FD5') {
            val ideograph = Normalizer.normalize(radical.toString(), Normalizer.Form.NFKC).singleOrNull() ?: continue
            if (present[ideograph.code] && !present[radical.code]) {
                put(hex(radical), hex(ideograph))
            }
        }
    }

    val empty: Boolean get() = replacements.isEmpty()

    fun fix(cmap: String): String = bfChars.replace(cmap) { block ->
        singleGlyph.replace(block.value) { entry ->
            val replacement = replacements[entry.groupValues[2]]
            if (replacement == null) entry.value else entry.groupValues[1] + replacement + ">"
        }
    }

    private fun hex(char: Char) = char.code.toString(16).uppercase(Locale.ROOT)

    private companion object {
        val bfChars = Regex("""(?s)\bbeginbfchar\b.*?\bendbfchar\b""")
        val singleGlyph = Regex("""(?m)^(<[0-9A-F]{2,4}> +<)(2F[0-9A-F]{2})>$""")
    }
}

private const val MAX_MAP_BYTES = 1024 * 1024
private const val MAX_OBJECTS = 100_000

/** Accept only the classic, single-section xref produced by our fresh PdfDocument. */
private class NativePdfIndex(
    val previous: Long,
    val trailer: String,
    val offsets: LongArray
)

private fun RandomAccessFile.nativeIndex(): NativePdfIndex? {
    val tail = readAscii(maxOf(0L, length() - 4096), 4096)
    val trailer = Regex("""(?s)trailer\n(<<.*?>>)\nstartxref\n(\d+)\n%%EOF\s*$""").find(tail) ?: return null
    val start = trailer.groupValues[2].toLongOrNull()?.takeIf { it in 1 until length() } ?: return null
    val offsets = readOffsets(start) ?: return null
    return NativePdfIndex(start, trailer.groupValues[1], offsets)
}

private fun RandomAccessFile.readOffsets(start: Long): LongArray? {
    seek(start)
    if (readLine() != "xref") return null
    val count = readLine()?.removePrefix("0 ")?.toIntOrNull()?.takeIf { it in 1..MAX_OBJECTS } ?: return null
    val offsets = LongArray(count)
    for (index in 0 until count) {
        val line = readLine()?.takeIf { index == 0 || it.endsWith(" 00000 n ") } ?: return null
        if (index == 0) continue
        offsets[index] = line.take(10).toLongOrNull()?.takeIf { it in 1 until start } ?: return null
    }
    return offsets
}

private fun RandomAccessFile.readAscii(start: Long, maxSize: Int): String {
    seek(start)
    val bytes = ByteArray(minOf(maxSize.toLong(), length() - start).toInt())
    readFully(bytes)
    return String(bytes, Charsets.ISO_8859_1)
}

private val unicodeObject = Regex("""(?m)^/ToUnicode (\d+) 0 R$""")
private val compressedMap = Regex("""^<</Filter /FlateDecode\n/Length (\d+)>> stream\n""")

private fun RandomAccessFile.fontMaps(index: NativePdfIndex): Set<Int> = buildSet {
    for (id in 1 until index.offsets.size) {
        val header = readAscii(index.offsets[id], 512)
        if (!header.startsWith("$id 0 obj\n<</Type /Font\n")) continue
        val target = unicodeObject.find(header.substringBefore(">>"))?.groupValues?.get(1)?.toIntOrNull()
        if (target != null && target in 1 until index.offsets.size) add(target)
    }
}

private fun RandomAccessFile.readMap(id: Int, offset: Long): String? {
    val header = readAscii(offset, 128)
    val prefix = "$id 0 obj\n"
    if (!header.startsWith(prefix)) return null
    val stream = compressedMap.find(header.removePrefix(prefix)) ?: return null
    val size = stream.groupValues[1].toIntOrNull()?.takeIf { it in 1..MAX_MAP_BYTES } ?: return null
    seek(offset + prefix.length + stream.value.length)
    val bytes = ByteArray(size)
    readFully(bytes)
    val plain = InflaterInputStream(bytes.inputStream()).use { input ->
        val result = ByteArrayOutputStream()
        val buffer = ByteArray(8192)
        while (result.size() <= MAX_MAP_BYTES) {
            val count = input.read(buffer)
            if (count < 0) break
            result.write(buffer, 0, count)
        }
        result.toByteArray()
    }
    if (plain.size > MAX_MAP_BYTES) return null
    return String(plain, Charsets.ISO_8859_1).takeIf { "begincmap" in it && "endcmap" in it }
}

/**
 * Append only replacement CMap objects and a chained xref. Native page streams, original
 * glyphs and embedded image bytes remain untouched. Unknown vendor layouts pass through.
 * Only called on an unpublished, freshly rendered private copy, never arbitrary input PDFs.
 */
internal fun preservePdfIdeographs(file: File, source: String) {
    val aliases = PdfAliases(source)
    if (aliases.empty) return
    RandomAccessFile(file, "rw").use { output ->
        val index = output.nativeIndex() ?: return
        val updates = sortedMapOf<Int, Long>()
        output.fontMaps(index).forEach { id ->
            val original = output.readMap(id, index.offsets[id]) ?: return@forEach
            val mapped = aliases.fix(original)
            if (original == mapped) return@forEach
            output.seek(output.length())
            updates[id] = output.filePointer
            output.writeBytes("$id 0 obj\n<</Length " + mapped.length + ">> stream\n")
            output.writeBytes(mapped)
            output.writeBytes("\nendstream\nendobj\n")
        }
        if (updates.isEmpty()) return
        output.seek(output.length())
        val pointer = output.filePointer
        output.writeBytes("xref\n")
        updates.forEach { (id, offset) ->
            output.writeBytes("$id 1\n" + offset.toString().padStart(10, '0') + " 00000 n \n")
        }
        output.writeBytes("trailer\n" + index.trailer.dropLast(2))
        output.writeBytes("\n/Prev " + index.previous + ">>\nstartxref\n$pointer\n%%EOF\n")
    }
}
