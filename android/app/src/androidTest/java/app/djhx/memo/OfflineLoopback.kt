package app.djhx.memo

import java.io.Closeable
import java.io.IOException
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.ServerSocket
import java.net.Socket
import java.util.concurrent.ConcurrentHashMap
import kotlin.concurrent.thread

/** A test-only disconnect switch for the disposable Go server on the same emulator. */
internal class OfflineLoopback(port: Int) : Closeable {
    private val loopback = InetAddress.getByName("127.0.0.1")
    private val upstream = InetSocketAddress(loopback, port)
    private val listener = ServerSocket(0, 8, loopback)
    private val sockets = ConcurrentHashMap.newKeySet<Socket>()
    val origin = "http://127.0.0.1:${listener.localPort}"

    @Volatile private var offline = false

    fun setDisconnected(value: Boolean) {
        offline = value
        // Break pooled connections too. Closing only the listener can leave HTTP keep-alive usable.
        if (value) sockets.forEach { disconnect(it) }
    }

    private fun disconnect(socket: Socket) {
        if (!sockets.remove(socket)) return
        try {
            socket.close()
        } catch (_: IOException) {
            // The peer or another copy thread may already be tearing down this connection.
        }
    }

    private val acceptor = thread(isDaemon = true) {
        while (!listener.isClosed) {
            val client = try {
                listener.accept()
            } catch (_: IOException) {
                // Closing the listener interrupts accept().
                break
            }
            sockets.add(client)
            if (offline) {
                disconnect(client)
            } else {
                connect(client)
            }
        }
    }

    private fun connect(client: Socket) {
        val server = Socket()
        sockets.add(server)
        try {
            // A refused or timed-out connection must not terminate the shared acceptor.
            server.connect(upstream, 1000)
            if (!offline && !client.isClosed) {
                copy(client, server)
                copy(server, client)
                return
            }
        } catch (_: IOException) {
            // The disposable server can be stopped or restarting.
        }
        disconnect(server)
        disconnect(client)
    }

    private fun copy(input: Socket, output: Socket) {
        thread(isDaemon = true) {
            try {
                input.getInputStream().copyTo(output.getOutputStream())
            } catch (_: IOException) {
                // Either peer or the test may close the connection mid-read.
            } finally {
                disconnect(input)
                disconnect(output)
            }
        }
    }

    override fun close() {
        listener.close()
        setDisconnected(true)
        acceptor.join(2000)
    }
}
