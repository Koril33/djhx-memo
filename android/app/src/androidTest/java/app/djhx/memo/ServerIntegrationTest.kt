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

/** 显式传入隔离测试服务器与单次邀请码才运行，不接触用户的真实账号。 */
@RunWith(AndroidJUnit4::class)
class ServerIntegrationTest {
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
        val response = JSONObject(app.invoke(request.toString()))
        assertTrue(
            "bridge action failed: $action (${response.optJSONObject("error")?.optString("code")})",
            response.optBoolean("ok")
        )
        return response.get("data")
    }

    private fun assertPendingAccount(app: MemoApp, id: String) {
        val pending = call(app, "state") as JSONObject
        assertEquals(id, pending.getJSONObject("profile").getString("id"))
        assertNotNull(pending.getJSONObject("sync").optJSONObject("bootstrap"))
        assertEquals(0, pending.getInt("local_import_count"))
        for (action in listOf("list", "import")) {
            val request = JSONObject().put("action", action).put("profile_id", id)
            if (action == "import") request.put("source_profile_id", "local")
            val response = JSONObject(app.invoke(request.toString()))
            assertFalse(response.getBoolean("ok"))
            assertEquals("BOOTSTRAP_NOT_READY", response.getJSONObject("error").getString("code"))
        }
    }

    private fun initialize(app: MemoApp) {
        val deadline = android.os.SystemClock.elapsedRealtime() + 30000
        do {
            val result = call(app, "sync", "wait" to true) as JSONObject
            assertTrue("Initial sync failed", result.isNull("error"))
            if (result.isNull("bootstrap")) return
            assertTrue("Initial sync did not finish", android.os.SystemClock.elapsedRealtime() < deadline)
            android.os.SystemClock.sleep(100)
        } while (true)
    }

    @Test fun offlineWriteSurvivesReopenAndCannotLeakToAnotherAccount() {
        val context = ApplicationProvider.getApplicationContext<Context>()
        val input = context.filesDir.resolve("offline-integration-fixture.json")
        assumeTrue("requires disposable loopback service and two fresh invitations", input.isFile)
        val fixture = JSONObject(input.readText())
        check(input.delete())
        val root = context.filesDir.resolve("offline-test-${UUID.randomUUID()}")
        val credentials = Credentials()
        val username = "offline_${UUID.randomUUID().toString().take(10)}"
        val password = UUID.randomUUID().toString() + "!Aa1"
        val body = "离线保存 ${UUID.randomUUID()}"
        fun open(name: String, store: Credentials) = MemoApp(root.resolve(name).absolutePath, store, true).also {
            call(it, "foreground", "active" to false)
        }
        try {
            OfflineLoopback(fixture.getInt("port")).use { connection ->
                fun register(app: MemoApp, key: String): String {
                    val result = call(
                        app,
                        "register",
                        "server_url" to connection.origin,
                        "invite_code" to fixture.getString(key),
                        "username" to if (key == "first") username else "other_${UUID.randomUUID().toString().take(10)}",
                        "password" to password,
                        "device_name" to "Android offline fixture"
                    ) as JSONObject
                    initialize(app)
                    return result.getJSONObject("profile").getString("id")
                }
                val (first, second, draft) = open("device", credentials).use { app ->
                    val second = register(app, "second")
                    val first = register(app, "first")
                    assertNotEquals(first, second)
                    connection.setDisconnected(true)
                    val note = call(
                        app,
                        "create",
                        "profile_id" to first,
                        "request_id" to UUID.randomUUID().toString(),
                        "content" to body
                    ) as JSONObject
                    assertEquals("saved", note.getString("save_state"))
                    val status = call(app, "sync", "wait" to true) as JSONObject
                    assertEquals("offline", status.getString("state"))
                    assertTrue(status.getInt("pending") > 0)
                    Triple(first, second, note)
                }
                open("device", credentials).use { app ->
                    val id = draft.getString("id")
                    assertTrue((call(app, "state") as JSONObject).getJSONObject("sync").getInt("pending") > 0)
                    call(app, "switch", "profile_id" to second)
                    val staleSave = JSONObject().put("action", "save").put("profile_id", first)
                        .put("id", id).put("expected_generation", draft.getString("generation")).put("content", "stale")
                    val rejected = JSONObject(app.invoke(staleSave.toString()))
                    assertEquals("PROFILE_CHANGED", rejected.getJSONObject("error").getString("code"))
                    connection.setDisconnected(false)
                    initialize(app)
                    assertEquals(0, (call(app, "list", "profile_id" to second) as JSONArray).length())
                    call(app, "switch", "profile_id" to "local")
                    assertEquals(0, (call(app, "list", "profile_id" to "local") as JSONArray).length())
                    call(app, "switch", "profile_id" to first)
                    val sync = call(app, "sync", "wait" to true) as JSONObject
                    assertEquals("synced", sync.getString("state"))
                    assertEquals(0, sync.getInt("pending"))
                }
                open("peer", Credentials()).use { peer ->
                    call(
                        peer,
                        "login",
                        "server_url" to connection.origin,
                        "username" to username,
                        "password" to password,
                        "device_name" to "Android offline peer"
                    )
                    initialize(peer)
                    val received = call(peer, "list") as JSONArray
                    assertEquals(1, received.length())
                    assertEquals(draft.getString("id"), received.getJSONObject(0).getString("id"))
                    assertTrue(body == received.getJSONObject(0).getString("content"))
                }
            }
        } finally {
            root.deleteRecursively()
        }
    }

    @Test fun invitationLoginExplicitImportTwoDeviceSyncAndRevocation() {
        val args = InstrumentationRegistry.getArguments()
        val server = args.getString("serverUrl").orEmpty()
        val invite = args.getString("inviteCode").orEmpty()
        assumeTrue("requires isolated integration server", server.isNotBlank() && invite.isNotBlank())
        val context = ApplicationProvider.getApplicationContext<Context>()
        val root = context.filesDir.resolve("server-test-${UUID.randomUUID()}")
        val first = MemoApp(root.resolve("first").absolutePath, Credentials(), true)
        val second = MemoApp(root.resolve("second").absolutePath, Credentials(), true)
        try {
            call(first, "foreground", "active" to false)
            call(second, "foreground", "active" to false)
            call(
                first,
                "create",
                "profile_id" to "local",
                "request_id" to UUID.randomUUID().toString(),
                "content" to "# 安卓联调\n中文😀 离线草稿"
            )
            val username = "android_${UUID.randomUUID().toString().take(12)}"
            val password = UUID.randomUUID().toString() + "!Aa1"
            val registered = call(
                first,
                "register",
                "server_url" to server,
                "username" to username,
                "password" to password,
                "invite_code" to invite,
                "device_name" to "Android integration first"
            ) as JSONObject
            val profile = registered.getJSONObject("profile").getString("id")
            assertEquals(0, registered.getInt("import_count"))
            assertPendingAccount(first, profile)
            initialize(first)
            assertEquals(1, (call(first, "state") as JSONObject).getInt("local_import_count"))
            assertEquals(0, (call(first, "list", "profile_id" to profile) as JSONArray).length())
            assertEquals(
                1,
                (
                    call(
                        first,
                        "import",
                        "profile_id" to profile,
                        "source_profile_id" to "local"
                    ) as JSONObject
                    ).getInt("imported")
            )
            assertEquals(
                0,
                (
                    call(
                        first,
                        "import",
                        "profile_id" to profile,
                        "source_profile_id" to "local"
                    ) as JSONObject
                    ).getInt("imported")
            )
            val beforeSelfPull = (call(first, "list", "profile_id" to profile) as JSONArray).getJSONObject(0)
            assertEquals(0, (call(first, "state") as JSONObject).getInt("local_import_count"))
            val generationBeforeSelfPull = beforeSelfPull.getString("generation")
            val synced = call(first, "sync", "wait" to true) as JSONObject
            assertEquals("synced", synced.getString("state"))
            val afterSelfPull = call(
                first,
                "get",
                "profile_id" to profile,
                "id" to beforeSelfPull.getString("id")
            ) as JSONObject
            assertEquals(generationBeforeSelfPull, afterSelfPull.getString("generation"))
            call(
                first,
                "save",
                "profile_id" to profile,
                "id" to beforeSelfPull.getString("id"),
                "expected_generation" to generationBeforeSelfPull,
                "content" to beforeSelfPull.getString("content") + "\n自同步确认后的原代次续写"
            )
            call(first, "sync", "wait" to true)
            val loggedIn = call(
                second,
                "login",
                "server_url" to server,
                "username" to username,
                "password" to password,
                "device_name" to "Android integration second"
            ) as JSONObject
            val secondProfile = loggedIn.getJSONObject("profile").getString("id")
            val secondDevice = loggedIn.getJSONObject("profile").getString("device_id")
            assertPendingAccount(second, secondProfile)
            initialize(second)
            assertEquals(
                1,
                (call(second, "list", "profile_id" to secondProfile, "query" to "中文") as JSONArray).length()
            )
            val devices = call(first, "devices") as JSONArray
            assertEquals(2, devices.length())
            call(first, "revoke_device", "id" to secondDevice)
            val revokedSync = call(second, "sync", "wait" to true) as JSONObject
            assertEquals("auth_required", revokedSync.getString("state"))
            assertEquals(1, (call(second, "list", "profile_id" to secondProfile) as JSONArray).length())
            call(second, "logout")
            assertEquals("local", (call(second, "state") as JSONObject).getJSONObject("profile").getString("kind"))
            call(first, "logout")
            assertEquals(1, (call(first, "list", "profile_id" to "local") as JSONArray).length())
        } finally {
            first.destroy()
            second.destroy()
            root.deleteRecursively()
        }
    }
}
