package app.djhx.memo

import android.content.ClipboardManager
import android.os.SystemClock
import android.view.accessibility.AccessibilityNodeInfo
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.lifecycle.ViewModelStore
import androidx.test.core.app.ActivityScenario
import androidx.test.core.app.ApplicationProvider
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith
import uniffi.djhx_memo_core.CredentialStore
import uniffi.djhx_memo_core.MemoApp
import java.net.HttpURLConnection
import java.net.URI
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap

/** Opt-in native Compose, JNI and Go test using a private temporary core root and fixture account. */
@RunWith(AndroidJUnit4::class)
class ShareWorkflowTest {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()

    private fun node(label: String, last: Boolean = false): AccessibilityNodeInfo? {
        fun find(current: AccessibilityNodeInfo): AccessibilityNodeInfo? {
            if (current.text?.toString() == label || current.contentDescription?.toString() == label) return current
            val children = 0 until current.childCount
            for (index in if (last) children.reversed() else children) {
                current.getChild(index)?.let { find(it)?.let { found -> return found } }
            }
            return null
        }
        return instrumentation.uiAutomation.rootInActiveWindow?.let(::find)
    }

    private fun waitFor(condition: () -> Boolean) {
        val until = SystemClock.elapsedRealtime() + 12000
        while (!condition() && SystemClock.elapsedRealtime() < until) SystemClock.sleep(50)
        assertTrue("Sharing UI did not settle", condition())
    }

    private fun click(label: String, last: Boolean = false) {
        waitFor { node(label, last) != null }
        var target = checkNotNull(node(label, last))
        while (!target.isClickable && target.parent != null) target = target.parent
        assertTrue(target.performAction(AccessibilityNodeInfo.ACTION_CLICK))
    }

    @Test fun noteMenuCreatesCopiesAndRevokesARealGrant() {
        val app = ApplicationProvider.getApplicationContext<MemoApplication>()
        val input = app.filesDir.resolve("share-integration-fixture.json")
        assumeTrue("requires opt-in isolated sharing fixture", input.isFile)
        val config = JSONObject(input.readText())
        input.delete()
        val origin = config.getString("server")
        val root = app.cacheDir.resolve("share-test-${UUID.randomUUID()}")
        val saved = ConcurrentHashMap<String, String>()
        val credentials = object : CredentialStore {
            override fun load(profileId: String): String? = saved[profileId]
            override fun save(profileId: String, token: String): Boolean {
                saved[profileId] = token
                return true
            }
            override fun remove(profileId: String) {
                saved.remove(profileId)
            }
        }
        val native = MemoApp(root.absolutePath, credentials, true)
        val gateway = object : CoreBridge {
            override suspend fun call(action: String, vararg fields: Pair<String, Any?>): Any =
                withContext(Dispatchers.IO) {
                    val request = JSONObject().put("action", action)
                    fields.forEach { (key, value) -> request.put(key, value ?: JSONObject.NULL) }
                    val result = JSONObject(native.invoke(request.toString()))
                    if (!result.getBoolean("ok")) throw CoreFailure(result.getJSONObject("error").getString("code"), "")
                    result.get("data")
                }
        }
        val store = ViewModelStore()
        val presentation = PresentationStore(app)
        val original = presentation.preferences
        try {
            val note = runBlocking {
                gateway.obj(
                    "register",
                    "server_url" to origin,
                    "invite_code" to config.getString("invite"),
                    "username" to "share_${UUID.randomUUID().toString().take(8)}",
                    "password" to "android share fixture password",
                    "device_name" to "Isolated Android QA"
                )
                gateway.obj("sync", "wait" to true)
                gateway.obj(
                    "create",
                    "request_id" to UUID.randomUUID().toString(),
                    "content" to "# Android share fixture"
                ).also { gateway.obj("sync", "wait" to true) }
            }
            // MainActivity would poll a second profile and invalidate this fixture's
            // process-wide clipboard owner, correctly making the share snapshot stale.
            ActivityScenario.launch(ComponentActivity::class.java).use { scenario ->
                lateinit var model: MemoModel
                scenario.onActivity { activity ->
                    model = MemoModel(app, gateway)
                    store.put("sharing", model)
                    presentation.update(DisplayPreferences("en", "light", "Asia/Shanghai"))
                    activity.setContent {
                        MemoPresentation(presentation) { MemoScreen(model, onLink = {}) }
                    }
                }
                waitFor { model.shareBinding() != null && !model.busy }
                scenario.onActivity { model.open(note) }
                waitFor { model.editorOpen && model.selected?.optString("id") == note.getString("id") }
                click("More")
                click("Share note")
                waitFor { node("Public link") != null }
                scenario.onActivity { presentation.update(DisplayPreferences("zh-CN", "dark", "Asia/Shanghai")) }
                waitFor { node("公开链接") != null && node("分享笔记") != null }
                scenario.onActivity { presentation.update(DisplayPreferences("en", "light", "Asia/Shanghai")) }
                click("Public link")
                val warning = "Anyone with the link can view, save or forward the cloud note and its uploaded images, " +
                    "including future synced text and images."
                waitFor { node(warning) != null }
                click("Create share link")
                lateinit var url: String
                val clipboard = app.getSystemService(ClipboardManager::class.java)
                waitFor { node("Copy link") != null }
                var previous: android.content.ClipData? = null
                scenario.onActivity { previous = clipboard.primaryClip }
                try {
                    click("Copy link")
                    waitFor { node("Link copied") != null }
                    scenario.onActivity { url = clipboard.primaryClip?.getItemAt(0)?.text.toString() }
                } finally {
                    scenario.onActivity {
                        previous?.let(clipboard::setPrimaryClip) ?: clipboard.clearPrimaryClip()
                    }
                }
                val path = URI(url).path
                assertTrue(path.matches(Regex("/s/[0-9A-Za-z]{12}")))
                assertEquals(200, publicStatus(origin + path))
                click("Stop sharing")
                waitFor { node("The old link will no longer serve the note or its images.") != null }
                assertEquals(200, publicStatus(origin + path))
                click("Stop sharing", last = true)
                waitFor { node("Create share link") != null && node("Copy link") == null }
                assertEquals(404, publicStatus(origin + path))
            }
        } finally {
            instrumentation.runOnMainSync {
                store.clear()
                presentation.update(original)
            }
            native.close()
            root.deleteRecursively()
        }
    }

    private fun publicStatus(address: String): Int {
        val response = URI(address).toURL().openConnection() as HttpURLConnection
        response.connectTimeout = 5000
        response.readTimeout = 5000
        return try {
            response.responseCode
        } finally {
            response.disconnect()
        }
    }
}
