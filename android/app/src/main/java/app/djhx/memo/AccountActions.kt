package app.djhx.memo

import org.json.JSONObject

/** UI account actions retain the editor barrier; the core owns credentials and account isolation. */
internal class AccountActions(
    private val gateway: CoreBridge,
    private val flush: suspend () -> Boolean,
    private val refresh: suspend () -> Unit,
    private val clearSelection: () -> Unit,
    private val message: (UiText) -> Unit,
    private val state: () -> JSONObject,
    private val profileId: () -> String
) {
    suspend fun authenticate(
        register: Boolean,
        server: String,
        username: String,
        password: String,
        invite: String,
        device: String,
        onSuccess: () -> Unit
    ) {
        if (!flush()) return
        val result = gateway.obj(
            if (register) "register" else "login",
            "server_url" to server,
            "username" to username,
            "password" to password,
            "invite_code" to invite,
            "device_name" to device
        )
        clearSelection()
        refresh()
        val target = result.optJSONObject("profile")?.optString("id").orEmpty()
        val current = state()
        if (target.isEmpty() || current.optJSONObject("profile")?.optString("id") != target ||
            current.optJSONObject("sync")?.optString("state") == "auth_required"
        ) {
            return
        }
        onSuccess()
        message(
            UiText(if (result.optInt("import_count") > 0) R.string.login_import_available else R.string.login_success)
        )
    }

    suspend fun importLocal(source: String, confirmation: ImageCopyConfirmation? = null): ImageCopyConfirmation? {
        if (!flush()) return null
        val target = profileId()
        val anchor = confirmation?.anchor ?: if (gateway is CoreGateway) {
            gateway.obj("attachment_editor_anchor", "profile_id" to target).getString("selection_revision")
        } else {
            null
        }
        if (confirmation != null && confirmation.target != target) return null
        val result = gateway.obj(
            "import",
            "profile_id" to target,
            "source_profile_id" to source,
            "selection_revision" to anchor,
            "ids" to confirmation?.ids,
            "attachments" to if (confirmation == null) "complete" else "text"
        )
        message(UiText(R.plurals.import_success, listOf(result.optInt("imported")), result.optInt("imported")))
        refresh()
        val blocked = result.optJSONArray("blocked") ?: return null
        if (blocked.length() == 0 || anchor == null || target != profileId()) return null
        val ids = org.json.JSONArray()
        val digests = mutableSetOf<String>()
        for (index in 0 until blocked.length()) {
            val row = blocked.getJSONObject(index)
            ids.put(row.getString("id"))
            val missing = row.getJSONArray("digests")
            for (item in 0 until missing.length()) digests.add(missing.getString(item))
        }
        return ImageCopyConfirmation(source, target, anchor, ids, digests.size)
    }

    suspend fun logout(profile: String) {
        if (!flush()) return
        val result = gateway.obj("logout", "profile_id" to profile)
        clearSelection()
        refresh()
        message(
            UiText(if (result.optBoolean("remote_revoked")) R.string.logout_success else R.string.logout_remote_pending)
        )
    }
}

internal data class ImageCopyConfirmation(
    val source: String,
    val target: String,
    val anchor: String,
    val ids: org.json.JSONArray,
    val missing: Int
)
