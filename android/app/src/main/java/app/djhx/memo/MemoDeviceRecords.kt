package app.djhx.memo

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import org.json.JSONObject

/** Device list and request ownership for the active account space. */
internal class MemoDeviceRecords(
    private val gateway: CoreBridge,
    private val coroutines: CoroutineScope,
    private val currentProfileId: () -> String,
    private val notify: (UiText) -> Unit,
) {
    var devices by mutableStateOf(emptyList<JSONObject>())
        private set
    var devicesLoading by mutableStateOf(false)
        private set
    var devicesRefreshing by mutableStateOf(false)
        private set
    var devicesError by mutableStateOf(false)
        private set
    var devicesStale by mutableStateOf(false)
        private set
    var revoking by mutableStateOf(false)
        private set
    var revokeError by mutableStateOf(false)
        private set
    var forgetError by mutableStateOf<Int?>(null)
        private set
    private var devicesSession = 0L
    internal val deviceSession: Long get() = devicesSession
    private var devicesJob: Job? = null

    /**
     * 设备列表读取独立于全局 action/busy：进入页面立即可用，请求状态只作用于设备区域。
     * 请求携带发起时的 profile 与 [devicesSession] 锚点；晚到回执跨账号/会话作废。
     * 已有缓存时后台刷新（不闪空），无缓存时进入加载态；失败保留旧数据并标记未刷新。
     */
    fun loadDevices() {
        if (devicesLoading || devicesRefreshing || revoking) return
        val profile = currentProfileId()
        if (devices.isEmpty()) {
            devicesLoading = true
            devicesError = false
        } else {
            devicesRefreshing = true
        }
        devicesStale = false
        val request = ++devicesSession
        devicesJob?.cancel()
        devicesJob = coroutines.launch {
            runMemoOperation {
                val found = gateway.array("devices", "profile_id" to profile).objects()
                if (request != devicesSession || profile != currentProfileId()) return@launch
                devices = found
                devicesLoading = false
                devicesRefreshing = false
                devicesError = false
                devicesStale = false
            }.onFailure {
                if (request != devicesSession || profile != currentProfileId()) return@launch
                devicesLoading = false
                devicesRefreshing = false
                if (devices.isEmpty()) devicesError = true else devicesStale = true
            }
        }
    }

    private suspend fun refreshDevicesAfterAction(profile: String, session: Long) {
        try {
            val refreshed = gateway.array("devices", "profile_id" to profile).objects()
            if (session == devicesSession && profile == currentProfileId()) devices = refreshed
        } catch (cancelled: kotlinx.coroutines.CancellationException) {
            throw cancelled
        } catch (_: Exception) {
            if (session == devicesSession && profile == currentProfileId()) devicesStale = true
        }
    }

    /** 删除已吊销记录，仅影响设备区域；旧列表和旧会话的回执不得复活该行。 */
    fun forgetDevice(id: String) {
        val target = devices.find { it.optString("id") == id } ?: return
        if (revoking || !target.optBoolean("can_remove") || target.isNull("revoked_at")) return
        val profile = currentProfileId()
        val session = ++devicesSession
        devicesJob?.cancel()
        devicesLoading = false
        devicesRefreshing = false
        revoking = true
        forgetError = null
        coroutines.launch {
            try {
                gateway.call("forget_device", "profile_id" to profile, "id" to id)
                if (session != devicesSession || profile != currentProfileId()) return@launch
                devices = devices.filterNot { it.optString("id") == id }
                notify(UiText(R.string.forget_device_done))
                refreshDevicesAfterAction(profile, session)
            } catch (cancelled: kotlinx.coroutines.CancellationException) {
                throw cancelled
            } catch (error: CoreFailure) {
                if (session != devicesSession || profile != currentProfileId()) return@launch
                forgetError = if (error.code == "DEVICE_NOT_REVOKED") R.string.device_not_revoked else R.string.forget_device_failed
                if (error.code == "DEVICE_NOT_REVOKED") refreshDevicesAfterAction(profile, session)
            } catch (_: Exception) {
                if (session == devicesSession && profile == currentProfileId()) forgetError = R.string.forget_device_failed
            } finally {
                if (session == devicesSession) revoking = false
            }
        }
    }

    /** 吊销保留确认对话框与局部互斥；收到服务端成功回执前不显示完成，失败行内提示。 */
    fun revokeDevice(id: String) {
        if (revoking) return
        val profile = currentProfileId()
        val session = ++devicesSession
        devicesJob?.cancel()
        devicesLoading = false
        devicesRefreshing = false
        revoking = true
        revokeError = false
        coroutines.launch {
            try {
                runMemoOperation {
                    gateway.call("revoke_device", "profile_id" to profile, "id" to id)
                    if (session != devicesSession || profile != currentProfileId()) return@launch
                    notify(UiText(R.string.revoke_success))
                    refreshDevicesAfterAction(profile, session)
                }.onFailure {
                    if (session == devicesSession && profile == currentProfileId()) revokeError = true
                }
            } finally {
                if (session == devicesSession) revoking = false
            }
        }
    }

    /** 切空间、注销或同账号重新登录后作废旧回执与设备缓存。 */
    fun invalidate() {
        devicesSession++
        devicesJob?.cancel()
        devicesJob = null
        devices = emptyList()
        devicesLoading = false
        devicesRefreshing = false
        devicesError = false
        devicesStale = false
        revoking = false
        revokeError = false
        forgetError = null
    }
}
