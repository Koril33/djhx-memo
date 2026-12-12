package app.djhx.memo

import java.io.Closeable
import java.io.IOException
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.net.SocketException
import java.util.concurrent.ConcurrentHashMap
import kotlin.concurrent.thread

/** A test-only disconnect switch for the disposable Go server on the same emulator. */
internal class OfflineLoopback(private val port: Int) : Closeable {
    private val loopback = InetAddress.getByName("127.0.0.1")
    private val listener = ServerSocket(0, 8, loopback)
    private val sockets = ConcurrentHashMap.newKeySet<Socket>()
    val origin = "http://127.0.0.1:${listener.localPort}"

    @Volatile private var offline = false

    fun setDisconnected(value: Boolean) {
        offline = value
        // Break pooled connections too. Closing only the listener can leave HTTP keep-alive usable.
        if (value) sockets.forEach { it.close() }
    }

    private val acceptor = thread(isDaemon = true) {
        while (!listener.isClosed) {
            val client = try {
                listener.accept()
            } catch (error: SocketException) {
                if (!listener.isClosed) throw error
                break
            }
            sockets.add(client)
            if (offline) {
                client.close()
                sockets.remove(client)
            } else {
                val server = Socket(loopback, port)
                sockets.add(server)
                copy(client, server)
                copy(server, client)
            }
        }
    }

    private fun copy(input: Socket, output: Socket) {
        thread(isDaemon = true) {
            try {
                input.getInputStream().copyTo(output.getOutputStream())
            } catch (_: IOException) {
                // Either peer or the test may close the connection mid-read.
            } finally {
                input.close()
                output.close()
                sockets.remove(input)
                sockets.remove(output)
            }
        }
    }

    override fun close() {
        listener.close()
        acceptor.join(2000)
        setDisconnected(true)
    }
}
