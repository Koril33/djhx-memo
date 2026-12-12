package app.djhx.memo

import android.content.Context
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import org.json.JSONObject

/** Owns global search requests and the source labels captured with each request. */
internal class MemoSearch(
    private val context: Context,
    private val gateway: CoreBridge,
    private val coroutines: CoroutineScope,
    private val state: () -> JSONObject,
    private val currentProfileId: () -> String,
) {
    var searchQuery by mutableStateOf("")
        private set
    var searchHits by mutableStateOf(emptyList<JSONObject>())
        private set
    var searchTruncated by mutableStateOf(false)
        private set

    /** 请求时捕获的 profile_id → 来源展示文案快照；迟到回执与切空间后整体作废。 */
    var searchSources by mutableStateOf(emptyMap<String, String>())
        private set
    var searchError by mutableStateOf(false)
        private set
    var searchLoading by mutableStateOf(false)
        private set
    private var searchRequest = 0L
    private var searchJob: Job? = null

    /** 全局搜索入口：固定范围（本机 + 当前账号，含两者普通回收站），防抖 150ms 后调用 core `search_notes`。 */
    fun search(value: String) {
        searchQuery = value
        if (value.isBlank()) {
            invalidate()
            return
        }
        searchJob?.cancel()
        searchLoading = true
        searchJob = coroutines.launch {
            delay(150)
            runSearch()
        }
    }

    /** 当前查询与固定范围失败后立即重试（跳过防抖）。 */
    fun retry() {
        if (searchQuery.isBlank()) return
        searchJob?.cancel()
        searchLoading = true
        searchJob = coroutines.launch { runSearch() }
    }

    private suspend fun runSearch() {
        val request = ++searchRequest
        // 同一快照内取得 selected 与来源，保证请求锚点与来源展示一致；晚到回执按序号作废。
        val profileId = currentProfileId()
        val sources = sourceSnapshot()
        runMemoOperation {
            val scope = JSONObject().put("kind", "local_and_current_account").put("include_deleted", true)
            val result = gateway.obj(
                "search_notes",
                "query" to searchQuery,
                "profile_id" to profileId,
                "scope" to scope
            )
            if (request == searchRequest) {
                searchHits = result.optJSONArray("hits")?.objects().orEmpty()
                searchTruncated = result.optBoolean("truncated")
                searchSources = sources
                searchError = false
                searchLoading = false
            }
        }.onFailure {
            if (request == searchRequest) {
                searchHits = emptyList()
                searchTruncated = false
                searchSources = emptyMap()
                searchError = true
                searchLoading = false
            }
        }
    }

    /** 从一次 registry 快照解析各 profile 的来源展示文案，供命中结果按 profile_id 取用。 */
    private fun sourceSnapshot(): Map<String, String> {
        return state().optJSONArray("profiles")?.objects().orEmpty().associate { profile ->
            profile.optString("id") to sourceLabel(profile)
        }
    }

    private fun sourceLabel(profile: JSONObject): String = when (profile.optString("kind")) {
        "account" -> {
            val identity = accountSourceIdentity(profile.optString("username"), profile.optString("label"))
            val host = serverHostDisplay(profile.optString("server_url"))
            if (identity == null || host == null) {
                context.getString(R.string.search_source_account)
            } else {
                "$identity · $host"
            }
        }
        else -> context.getString(R.string.search_source_local)
    }

    /** 空间切换、登出或快照失效时作废旧回执与来源快照，避免旧结果覆盖新状态。 */
    fun invalidate() {
        searchRequest++
        searchJob?.cancel()
        searchJob = null
        searchHits = emptyList()
        searchSources = emptyMap()
        searchTruncated = false
        searchError = false
        searchLoading = false
    }

    fun clear() {
        searchQuery = ""
        invalidate()
    }
}
