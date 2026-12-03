package app.djhx.memo

import android.content.Context
import androidx.test.core.app.ApplicationProvider
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith
import uniffi.djhx_memo_core.CredentialStore
import uniffi.djhx_memo_core.MemoApp
import java.util.UUID

/** Opt-in real JNI/Go device management; fixtures must use an isolated loopback server. */
@RunWith(AndroidJUnit4::class)
class DeviceRecordRemovalTest {
    private class Credentials : CredentialStore {
        private val values = java.util.concurrent.ConcurrentHashMap<String, String>()
        override fun load(profileId: String): String? = values[profileId]
        override fun save(profileId: String, token: String): Boolean {
            values[profileId] = token
            return true
        }
        override fun remove(profileId: String) { values.remove(profileId) }
    }
    private fun call(app: MemoApp, action: String, vararg fields: Pair<String, Any>): Any {
        val request = JSONObject().put("action", action)
        fields.forEach { (key, value) -> request.put(key, value) }
        val result = JSONObject(app.invoke(request.toString()))
        assertTrue(
            "bridge failed: $action (${result.optJSONObject("error")?.optString("code")})",
            result.getBoolean("ok")
        )
        return result.get("data")
    }

    private fun syncUntilReady(app: MemoApp) {
        val deadline = android.os.SystemClock.elapsedRealtime() + 30000
        do {
            val status = call(app, "sync", "wait" to true) as JSONObject
            assertTrue("Unexpected initial sync error", status.isNull("error"))
            if (status.isNull("bootstrap")) break
            assertTrue("Initial snapshot did not finish", android.os.SystemClock.elapsedRealtime() < deadline)
            android.os.SystemClock.sleep(100)
        } while (true)
    }

    @Test fun realRevocationRemovalAndReauthenticationPreserveLocalNotes() {
        val args = InstrumentationRegistry.getArguments()
        val server = args.getString("serverUrl").orEmpty()
        assumeTrue(server.startsWith("http://127.0.0.1:") || server.startsWith("https://127.0.0.1:"))
        val user = args.getString("fixtureUser").orEmpty()
        val password = args.getString("fixturePassword").orEmpty()
        assumeTrue(user.isNotEmpty() && password.isNotEmpty())
        val context = ApplicationProvider.getApplicationContext<Context>()
        val root = context.filesDir.resolve("record-test-${UUID.randomUUID()}")
        val a = MemoApp(root.resolve("a").absolutePath, Credentials(), true)
        val b = MemoApp(root.resolve("b").absolutePath, Credentials(), true)
        fun login(
            app: MemoApp
        ) = call(
            app,
            "login",
            "server_url" to server,
            "username" to user,
            "password" to password,
            "device_name" to "Android record fixture"
        ) as JSONObject
        try {
            call(a, "foreground", "active" to false)
            call(b, "foreground", "active" to false)
            val profile = login(a).getJSONObject("profile").getString("id")
            val target = login(b).getJSONObject("profile").getString("device_id")
            syncUntilReady(a)
            syncUntilReady(b)
            val retained = call(
                a,
                "create",
                "profile_id" to profile,
                "request_id" to UUID.randomUUID().toString(),
                "content" to "Synthetic pending Android note"
            ) as JSONObject
            call(a, "revoke_device", "profile_id" to profile, "id" to target)
            val before = call(a, "devices", "profile_id" to profile) as JSONArray
            assertTrue(
                (0 until before.length()).any {
                    before.getJSONObject(it).optString("id") == target && before.getJSONObject(it).optBoolean("can_remove")
                }
            )
            repeat(2) {
                assertTrue(
                    (
                        call(
                            a,
                            "forget_device",
                            "profile_id" to profile,
                            "id" to target
                        ) as JSONObject
                        ).getBoolean("forgotten")
                )
            }
            val after = call(a, "devices", "profile_id" to profile) as JSONArray
            assertFalse((0 until after.length()).any { after.getJSONObject(it).optString("id") == target })
            val old = call(b, "sync", "wait" to true) as JSONObject
            assertEquals("AUTH_REQUIRED", old.getJSONObject("error").getString("code"))
            assertEquals(target, login(b).getJSONObject("profile").getString("device_id"))
            val again = call(a, "devices", "profile_id" to profile) as JSONArray
            assertTrue(
                (0 until again.length()).any {
                    again.getJSONObject(it).optString("id") == target && !again.getJSONObject(it).optBoolean("can_remove")
                }
            )
            val local = call(a, "get", "profile_id" to profile, "id" to retained.getString("id")) as JSONObject
            assertEquals(retained.getString("content"), local.getString("content"))
        } finally {
            a.destroy()
            b.destroy()
        }
    }
}
