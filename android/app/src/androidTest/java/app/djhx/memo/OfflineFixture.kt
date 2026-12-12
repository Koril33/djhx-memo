package app.djhx.memo

import android.util.JsonReader
import android.util.JsonToken
import java.io.File
import java.io.IOException

/** One-use test input. Keep invitation values out of generated toString() and parser diagnostics. */
internal class OfflineFixture private constructor(val port: Int, val first: String, val second: String) {
    companion object {
        private const val INVALID = "Invalid offline integration fixture"

        fun consume(input: File): OfflineFixture {
            // Parsing errors can include the original input. Never propagate their message or cause.
            try {
                return JsonReader(input.bufferedReader()).use { parse(it) }
            } catch (_: IOException) {
                error(INVALID)
            } catch (_: IllegalStateException) {
                error(INVALID)
            } catch (_: NumberFormatException) {
                error(INVALID)
            } finally {
                check(input.delete()) { "Cannot remove offline integration fixture" }
            }
        }

        private fun parse(reader: JsonReader): OfflineFixture {
            reader.beginObject()
            val fields = mutableMapOf<String, String>()
            while (reader.hasNext()) {
                val name = reader.nextName()
                val expected = when (name) {
                    "port" -> JsonToken.NUMBER
                    "first", "second" -> JsonToken.STRING
                    else -> error(INVALID)
                }
                check(name !in fields && reader.peek() == expected)
                fields[name] = reader.nextString()
            }
            reader.endObject()
            check(reader.peek() == JsonToken.END_DOCUMENT)
            val port = fields["port"]?.toIntOrNull() ?: error(INVALID)
            val first = fields["first"].orEmpty()
            val second = fields["second"].orEmpty()
            check(port in 1..65535 && first.isNotBlank() && second.isNotBlank() && first != second)
            return OfflineFixture(port, first, second)
        }
    }
}
