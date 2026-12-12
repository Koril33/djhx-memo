package app.djhx.memo

import android.content.Context
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import org.json.JSONObject
import uniffi.djhx_memo_core.UpdateService

/** Android supplies lifecycle and network samples. The core alone decides when to check or download. */
internal class ForegroundUpdates(
    app: Context,
    private val scope: CoroutineScope,
    private val service: () -> UpdateService,
    private val blocked: () -> Boolean,
    private val transferring: () -> Boolean,
    private val publish: suspend (JSONObject) -> Unit,
    private val automatic: suspend (Long) -> Unit
) {
    private val connectivity = app.getSystemService(ConnectivityManager::class.java)
    private val observations = Mutex()
    private var timer: Job? = null
    private val activation = UpdateActivation()
    private var callbackRegistered = false
    private var automaticPending = false
    private var requested = 0L
    val generation: Long get() = activation.generation

    private val callback = object : ConnectivityManager.NetworkCallback() {
        override fun onAvailable(network: Network) = wake()
        override fun onLost(network: Network) = wake()
        override fun onCapabilitiesChanged(network: Network, networkCapabilities: NetworkCapabilities) = wake()
    }

    fun current(ticket: Long): Boolean = activation.current(ticket)

    fun foreground(active: Boolean) {
        activation.change(active)
        if (active) {
            callbackRegistered = callbackRegistered || runCatching {
                connectivity?.registerDefaultNetworkCallback(callback, Handler(Looper.getMainLooper())) ?: return@runCatching false
                true
            }.getOrDefault(false)
            wake()
        } else {
            timer?.cancel()
            requested++
            if (callbackRegistered) {
                runCatching { connectivity?.unregisterNetworkCallback(callback) }
                callbackRegistered = false
            }
            // Never queue cancellation behind a blocking check/download. Serialize only the short observations.
            scope.launch { observe(false) }
        }
    }

    private fun network(): String = runCatching {
        val manager = connectivity ?: return@runCatching "unknown"
        val route = manager.activeNetwork ?: return@runCatching "offline"
        val caps = manager.getNetworkCapabilities(route) ?: return@runCatching "unknown"
        when {
            !caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET) -> "offline"
            !caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_VALIDATED) -> "unknown"
            manager.isActiveNetworkMetered -> "metered"
            route != manager.activeNetwork -> "unknown"
            else -> "unmetered"
        }
    }.getOrDefault("unknown")

    private suspend fun observe(active: Boolean): JSONObject = observations.withLock {
        withContext(Dispatchers.IO) {
            val cost = if (active) network() else "offline"
            val now = SystemClock.elapsedRealtime().toULong()
            JSONObject(service().observeEnvironment(active && activation.visible, cost, now))
        }
    }

    /** Refresh before manual work too, so even a command issued on the first frame has current visibility. */
    suspend fun sample() = observe(true)

    fun wake() {
        if (!activation.visible) return
        timer?.cancel()
        val request = ++requested
        val ticket = generation
        scope.launch {
            val state = observe(true)
            if (!current(ticket) || request != requested) return@launch
            publish(state)
            if (!current(ticket) || request != requested) return@launch
            val now = SystemClock.elapsedRealtime()
            val startup = activation.remaining(now, blocked())
            val due = startup == 0L && state.nullableString("automatic_action") != null
            if (!automaticPending && !blocked() && due) {
                automaticPending = true
                timer = scope.launch {
                    delay(500)
                    wake()
                }
                try {
                    automatic(ticket)
                } finally {
                    automaticPending = false
                    // Never chain directly from check to download. Sample visibility and cost again.
                    wake()
                }
            } else {
                timer = scope.launch {
                    delay(nextDelay(startup, state))
                    wake()
                }
            }
        }
    }

    private fun nextDelay(startup: Long, state: JSONObject): Long {
        if (automaticPending || transferring() || state.optString("phase") == "downloading") return 1000L
        if (startup > 0) return startup
        val next = state.optLong("next_check_ms", 60000L).coerceIn(1000L, 60000L)
        val expiry = state.optLong("catalog_expires_at")
        val remaining = expiry * 1000L - System.currentTimeMillis()
        return if (remaining > 0) minOf(next, remaining) else next
    }
}
