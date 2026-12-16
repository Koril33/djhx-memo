package app.djhx.memo

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.pulltorefresh.PullToRefreshDefaults
import androidx.compose.material3.pulltorefresh.PullToRefreshState
import androidx.compose.material3.pulltorefresh.pullToRefresh
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.launch

internal enum class ListRefreshAction { DISABLED, OFFLINE, FOLLOW, REQUEST }

/** Only describes how a gesture is routed. The core owns retries and synchronization. */
internal fun listRefreshAction(
    account: Boolean,
    readOnly: Boolean,
    blocked: Boolean,
    syncState: String?,
    online: Boolean
): ListRefreshAction = when {
    !account || readOnly || blocked -> ListRefreshAction.DISABLED
    syncState == "syncing" -> ListRefreshAction.FOLLOW
    syncState !in setOf("synced", "pending", "error", "offline") -> ListRefreshAction.DISABLED
    !online -> ListRefreshAction.OFFLINE
    else -> ListRefreshAction.REQUEST
}

/** A pull owns the indicator and awaits the specific round selected by core. */
internal class ListRefresh(
    private val model: MemoModel,
    private val gateway: CoreBridge,
    private val reload: suspend () -> Unit,
    private val notice: (Int) -> Unit
) {
    private var owner by mutableStateOf<Any?>(null)
    val running: Boolean get() = owner != null
    fun invalidate() { owner = null }

    private fun blocked(): Boolean = with(model) {
        busy || updateLocked || selecting || editorOpen || trash || bootstrap != null
    }

    fun action(online: Boolean): ListRefreshAction {
        val profile = model.state.optJSONObject("profile")
        return listRefreshAction(
            account = profile?.optString("kind") == "account",
            readOnly = profile?.optBoolean("read_only") == true,
            blocked = blocked(),
            syncState = model.state.optJSONObject("sync")?.optString("state"),
            online = online
        )
    }

    fun pull(online: Boolean) {
        if (running) return
        val intent = action(online)
        if (intent == ListRefreshAction.DISABLED) return
        if (intent == ListRefreshAction.OFFLINE) {
            notice(R.string.error_network)
            return
        }
        val profile = model.state.optJSONObject("profile")?.optString("id") ?: return
        val request = Any()
        owner = request
        model.viewModelScope.launch {
            try {
                val outcome = runMemoOperation {
                    // The normal state poll may skip the end of one round and see a later one.
                    // Join in core even if the UI has already observed an automatic round.
                    val response = gateway.obj("sync", "profile_id" to profile, "wait" to true, "join_running" to true)
                    if (owner === request && !blocked()) reload()
                    response
                }
                if (owner !== request || blocked()) return@launch
                outcome.onFailure { notice(errorResource((it as? CoreFailure)?.code)) }
                val info = outcome.getOrNull()
                val code = info?.optJSONObject("error")?.optString("code")
                when {
                    info?.optString("state") == "auth_required" -> notice(R.string.error_auth_required)
                    info?.optString("state") == "recovery_required" -> notice(R.string.error_recovery)
                    code == "SESSION_CHANGED" -> notice(R.string.error_session)
                    info?.optString("state") == "offline" -> notice(R.string.error_network)
                    info?.optString("state") == "error" -> notice(R.string.cloud_error)
                }
            } finally {
                if (owner === request) invalidate()
            }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun RefreshableNotes(
    model: MemoModel,
    online: Boolean,
    indicator: @Composable BoxScope.(PullToRefreshState, Boolean) -> Unit = { state, refreshing ->
        PullToRefreshDefaults.Indicator(
            state = state,
            isRefreshing = refreshing,
            modifier = Modifier.align(Alignment.TopCenter)
        )
    },
    content: @Composable () -> Unit
) {
    key(model.state.optJSONObject("profile")?.optString("id")) {
        val refresh = model.listRefresh
        val enabled = refresh.action(online) != ListRefreshAction.DISABLED
        // Discard the transient drag and the nested-scroll node together on mode changes.
        // The list remains in composition so its own scroll position survives.
        val state = if (enabled) remember { PullToRefreshState() } else null
        val refreshing = enabled && refresh.running
        val gesture = if (state == null) {
            Modifier
        } else {
            var releases by remember { mutableIntStateOf(0) }
            LaunchedEffect(releases) {
                // Material 1.3 holds at the threshold until it sees true -> false.
                // Offline and same-frame completions never enter the refreshing UI.
                if (releases > 0 && !refreshing) state.animateToHidden()
            }
            Modifier.pullToRefresh(isRefreshing = refreshing, state = state) {
                refresh.pull(online)
                releases++
            }
        }
        Box(Modifier.fillMaxSize().then(gesture)) {
            content()
            if (state != null) indicator(state, refreshing)
        }
    }
}
