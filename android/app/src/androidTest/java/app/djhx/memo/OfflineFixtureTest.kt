package app.djhx.memo

import android.content.Context
import androidx.test.core.app.ApplicationProvider
import androidx.test.ext.junit.runners.AndroidJUnit4
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.ServerSocket
import java.net.Socket
import java.net.URI

/** Exercise the instrumentation harness without an actual invitation or registered account. */
@RunWith(AndroidJUnit4::class)
class OfflineFixtureTest {
    private fun input(text: String): File {
        val context = ApplicationProvider.getApplicationContext<Context>()
        return File.createTempFile("offline-input-", ".json", context.cacheDir).apply { writeText(text) }
    }

    @Test fun validInputsAreConsumedAtBothPortLimits() {
        for (port in listOf(1, 65535)) {
            val file = input("""{"port":$port,"first":"alpha","second":"beta"}""")
            val fixture = OfflineFixture.consume(file)
            assertFalse(file.exists())
            assertEquals(port, fixture.port)
            assertTrue(fixture.first == "alpha" && fixture.second == "beta")
        }
    }

    @Test fun invalidInputsAreDeletedAndOnlyReportAFixedMessage() {
        val cases = listOf(
            """{"first":"sensitive-marker","second":""",
            """{"first":"sensitive-marker","port":7777}""",
            """{"first":"sensitive-marker","second":true,"port":7777}""",
            """{"first":"sensitive-marker","second":" ","port":7777}""",
            """{"first":"sensitive-marker","second":"sensitive-marker","port":7777}"""
        ) + listOf("-1", "0", "65536", "4294967297", "1.5", "\"1234\"").map {
            """{"first":"sensitive-marker","second":"beta","port":$it}"""
        }
        for (source in cases) {
            val file = input(source)
            val failure = assertThrows(IllegalStateException::class.java) { OfflineFixture.consume(file) }
            assertFalse(file.exists())
            assertEquals("Invalid offline integration fixture", failure.message)
            assertNull(failure.cause)
            assertFalse(failure.stackTraceToString().contains("sensitive-marker"))
        }
    }

    @Test fun refusedUpstreamClosesClientAndTheSameProxyRecovers() {
        val host = InetAddress.getByName("127.0.0.1")
        val reserved = ServerSocket(0, 1, host)
        val port = reserved.localPort
        reserved.use { OfflineLoopback(port) }.use { proxy ->
            val relay = InetSocketAddress(host, URI(proxy.origin).port)
            Socket().use { client ->
                client.soTimeout = 3000
                client.connect(relay, 3000)
                assertEquals(-1, client.getInputStream().read())
            }
            ServerSocket(port, 1, host).use { upstream -> assertRoundTrip(relay, upstream) }
        }
    }

    private fun assertRoundTrip(relay: InetSocketAddress, upstream: ServerSocket) {
        upstream.soTimeout = 3000
        Socket().use { client ->
            client.soTimeout = 3000
            client.connect(relay, 3000)
            upstream.accept().use { peer ->
                peer.soTimeout = 3000
                client.getOutputStream().write(42)
                assertEquals(42, peer.getInputStream().read())
                peer.getOutputStream().write(43)
                assertEquals(43, client.getInputStream().read())
            }
        }
    }
}
