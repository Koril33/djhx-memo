package app.djhx.memo

import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalContext
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.flow.buffer
import kotlinx.coroutines.flow.callbackFlow

/** Reports only whether Android has an internet-capable default route, not whether the memo service is reachable. */
@Composable
internal fun rememberInternetRouteAvailable(): Boolean {
    val context = LocalContext.current
    val manager = remember(context) { context.getSystemService(ConnectivityManager::class.java) }
    val initial = remember(manager) { manager?.hasInternetRoute() ?: true }
    val available by produceState(initial, manager) {
        val connectivity = manager ?: return@produceState
        connectivity.defaultRouteChanges().collect { value = connectivity.hasInternetRoute() }
    }
    return available
}

private fun ConnectivityManager.hasInternetRoute(): Boolean {
    val network = activeNetwork ?: return false
    // A callback can arrive during handoff; unknown capabilities alone do not prove that the device is offline.
    return getNetworkCapabilities(network)?.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET) != false
}

private fun ConnectivityManager.defaultRouteChanges() = callbackFlow {
    val callback = object : ConnectivityManager.NetworkCallback() {
        override fun onAvailable(network: Network) { trySend(Unit) }
        override fun onLost(network: Network) { trySend(Unit) }
        override fun onCapabilitiesChanged(network: Network, networkCapabilities: NetworkCapabilities) { trySend(Unit) }
    }
    registerDefaultNetworkCallback(callback)
    trySend(Unit)
    awaitClose { unregisterNetworkCallback(callback) }
}.buffer(Channel.CONFLATED)
