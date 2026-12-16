package app.djhx.memo

import android.os.SystemClock
import android.view.InputDevice
import android.view.MotionEvent
import android.view.accessibility.AccessibilityNodeInfo
import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.pulltorefresh.PullToRefreshState
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.Modifier
import androidx.lifecycle.ViewModelStore
import androidx.test.core.app.ActivityScenario
import androidx.test.core.app.ApplicationProvider
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.runBlocking
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicReference

/** Saved-account presentation and reauthentication intent are exercised in real Compose. */
@RunWith(AndroidJUnit4::class)
class AccountSettingsTest {
    private class Accounts(var firstAccountSync: String = "auth_required") : CoreBridge {
        var active = "account-a"

        @Volatile
        var rounds = 0

        @Volatile
        var joins = 0

        var syncResult = "synced"
        val finish = CompletableDeferred<Unit>()
        val finishRunning = CompletableDeferred<Unit>()
        private fun profile(id: String) = JSONObject().put("id", id).put("kind", "account")
            .put("label", "$id · https://fixture.invalid").put("username", id)
            .put("server_url", "https://fixture.invalid").put("read_only", false)
        override suspend fun call(action: String, vararg fields: Pair<String, Any?>): Any = when (action) {
            "state" -> JSONObject().put("profile", profile(active))
                .put("profiles", JSONArray().put(profile("account-a")).put(profile("account-b")))
                .put("event_seq", active).put("redirects", JSONObject())
                .put("credential_persistent", true)
                .put("sync", JSONObject().put("state", if (active == "account-a") firstAccountSync else "synced"))
            "list" -> JSONArray()
            "sync" -> {
                assertEquals(active, fields.toMap()["profile_id"])
                assertEquals(true, fields.toMap()["wait"])
                assertEquals(true, fields.toMap()["join_running"])
                if (active == "account-a" && firstAccountSync == "syncing") {
                    joins++
                    finishRunning.await()
                } else {
                    rounds++
                    finish.await()
                }
                JSONObject().put("state", syncResult).apply {
                    if (syncResult == "auth_required") put("error", JSONObject().put("code", "AUTH_REQUIRED"))
                }
            }
            "get" -> JSONObject().put("id", "fixture-note").put("content", "Synthetic saved note")
            "switch" -> {
                active = fields.toMap()["profile_id"].toString()
                JSONObject()
            }
            else -> error("Unexpected account UI fixture action")
        }
    }

    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private fun node(label: String): AccessibilityNodeInfo? {
        fun find(current: AccessibilityNodeInfo): AccessibilityNodeInfo? {
            val matchesText = current.text?.lineSequence()?.any { it == label } == true
            if (matchesText || current.contentDescription?.toString() == label) return current
            for (index in 0 until current.childCount) current.getChild(
                index
            )?.let { find(it)?.let { found -> return found } }
            return null
        }
        return instrumentation.uiAutomation.rootInActiveWindow?.let(::find)
    }

    private fun waitFor(condition: () -> Boolean) {
        val until = SystemClock.elapsedRealtime() + 10000
        while (!condition() && SystemClock.elapsedRealtime() < until) SystemClock.sleep(50)
        assertTrue("Account UI fixture did not settle", condition())
    }

    private fun click(label: String) {
        waitFor { node(label) != null }
        var target = checkNotNull(node(label))
        while (!target.isClickable && target.parent != null) target = target.parent
        assertTrue(target.performAction(AccessibilityNodeInfo.ACTION_CLICK))
    }

    private fun pullFromTop() {
        val display = ApplicationProvider.getApplicationContext<MemoApplication>().resources.displayMetrics
        val down = SystemClock.uptimeMillis()
        fun send(action: Int, fraction: Float) {
            val event = MotionEvent.obtain(
                down,
                SystemClock.uptimeMillis(),
                action,
                display.widthPixels / 2f,
                display.heightPixels * fraction,
                0
            )
            try {
                event.source = InputDevice.SOURCE_TOUCHSCREEN
                assertTrue(instrumentation.uiAutomation.injectInputEvent(event, true))
            } finally {
                event.recycle()
            }
        }
        send(MotionEvent.ACTION_DOWN, .36f)
        repeat(16) { i ->
            SystemClock.sleep(16)
            send(MotionEvent.ACTION_MOVE, .36f + .03f * (i + 1))
        }
        send(MotionEvent.ACTION_UP, .84f)
    }

    @Test fun pullUsesOneAccountRoundAndSettingsStayInTheSameWindow() {
        val app = ApplicationProvider.getApplicationContext<MemoApplication>()
        val store = ViewModelStore()
        val account = Accounts("synced")
        val original = PresentationStore(app).preferences
        lateinit var model: MemoModel
        try {
            ActivityScenario.launch(MainActivity::class.java).use { scenario ->
                scenario.onActivity { activity ->
                    model = MemoModel(app, account)
                    store.put("pull", model)
                    activity.presentation.update(DisplayPreferences("en", "dark", "Asia/Shanghai"))
                    activity.setContent {
                        MemoPresentation(activity.presentation) { MemoScreen(model, onLink = {}) }
                    }
                }
                waitFor { model.state.optJSONObject("sync")?.optString("state") == "synced" && node("More") != null }
                val windowId = checkNotNull(node("More")).windowId
                click("More")
                waitFor { node("Export notes (ZIP)") != null && node("Trash") != null }
                click("Settings")
                waitFor { node("Spaces and accounts") != null }
                assertEquals(windowId, checkNotNull(node("Spaces and accounts")).windowId)
                assertNull(node("More"))
                click("Close settings")
                waitFor { node("More") != null }
                pullFromTop()
                waitFor { account.rounds == 1 && model.listRefresh.running }
                scenario.onActivity { model.listRefresh.pull(true) }
                assertEquals(1, account.rounds)
                account.finish.complete(Unit)
                waitFor { !model.listRefresh.running }
                assertNull(model.actionNotice)
                scenario.onActivity {
                    model.listRefresh.pull(false)
                    assertEquals(R.string.error_network, model.actionNotice?.resource)
                    account.firstAccountSync = "syncing"
                }
                waitFor { model.state.optJSONObject("sync")?.optString("state") == "syncing" }
                scenario.onActivity {
                    model.listRefresh.pull(true)
                    assertTrue(model.listRefresh.running)
                    account.firstAccountSync = "synced"
                    account.finishRunning.complete(Unit)
                }
                waitFor { !model.listRefresh.running }
                assertEquals(1, account.rounds)
                assertEquals(1, account.joins)
            }
        } finally {
            instrumentation.runOnMainSync {
                store.clear()
                PresentationStore(app).update(original)
            }
        }
    }

    @Test fun joiningARoundReportsItsAuthFailureEvenWhenTheNextStateIsSynced() {
        val app = ApplicationProvider.getApplicationContext<MemoApplication>()
        val store = ViewModelStore()
        val account = Accounts("syncing").apply { syncResult = "auth_required" }
        lateinit var model: MemoModel
        try {
            instrumentation.runOnMainSync {
                model = MemoModel(app, account)
                store.put("join", model)
                model.listRefresh.pull(true)
                assertTrue(model.listRefresh.running)
                account.firstAccountSync = "synced"
            }
            waitFor { model.state.optJSONObject("sync")?.optString("state") == "synced" }
            assertTrue(model.listRefresh.running)
            account.finishRunning.complete(Unit)
            waitFor { !model.listRefresh.running }
            assertEquals(1, account.joins)
            assertEquals(0, account.rounds)
            assertEquals(R.string.error_auth_required, model.actionNotice?.resource)
        } finally {
            instrumentation.runOnMainSync { store.clear() }
        }
    }

    @Test fun openingACrossSpaceSearchHitDetachesThePreviousRefresh() {
        val app = ApplicationProvider.getApplicationContext<MemoApplication>()
        val store = ViewModelStore()
        val account = Accounts("synced").apply { syncResult = "error" }
        lateinit var model: MemoModel
        try {
            instrumentation.runOnMainSync {
                model = MemoModel(app, account)
                store.put("switch", model)
                model.listRefresh.pull(true)
                assertTrue(model.listRefresh.running)
                model.openSearchHit(JSONObject().put("profile_id", "account-b").put("note_id", "fixture-note"))
            }
            waitFor { model.editorOpen && account.active == "account-b" }
            instrumentation.runOnMainSync {
                assertFalse(model.listRefresh.running)
                model.backToList()
                account.finish.complete(Unit)
            }
            instrumentation.runOnMainSync {
                assertFalse(model.editorOpen)
                assertNull(model.actionNotice)
                assertEquals(1, account.rounds)
            }
        } finally {
            instrumentation.runOnMainSync { store.clear() }
        }
    }

    @OptIn(ExperimentalMaterial3Api::class)
    @Test
    fun offlineAndFastPullsSettleAndModeChangesDiscardTheGesture() {
        val app = ApplicationProvider.getApplicationContext<MemoApplication>()
        val store = ViewModelStore()
        val account = Accounts("synced").apply { finish.complete(Unit) }
        val online = mutableStateOf(false)
        val routeApplied = AtomicBoolean(false)
        val indicator = AtomicReference<PullToRefreshState?>()
        lateinit var model: MemoModel
        try {
            ActivityScenario.launch(MainActivity::class.java).use { scenario ->
                scenario.onActivity { activity ->
                    model = MemoModel(app, account)
                    store.put("release", model)
                    activity.setContent {
                        val route = online.value
                        SideEffect { routeApplied.set(route) }
                        RefreshableNotes(model, route, indicator = { state, _ ->
                            DisposableEffect(state) {
                                indicator.set(state)
                                onDispose { indicator.compareAndSet(state, null) }
                            }
                        }) { Box(Modifier.fillMaxSize().verticalScroll(rememberScrollState())) }
                    }
                }
                waitFor { indicator.get() != null }
                val initial = checkNotNull(indicator.get())
                pullFromTop()
                waitFor { model.actionNotice?.resource == R.string.error_network && initial.distanceFraction == 0f }
                assertEquals(0, account.rounds)
                scenario.onActivity {
                    model.dismissActionNotice(checkNotNull(model.actionNotice))
                    online.value = true
                }
                waitFor { routeApplied.get() }
                pullFromTop()
                waitFor { account.rounds == 1 && !model.listRefresh.running && initial.distanceFraction == 0f }
                assertNull(model.actionNotice)
                scenario.onActivity { account.syncResult = "error" }
                pullFromTop()
                waitFor { model.actionNotice?.resource == R.string.cloud_error && initial.distanceFraction == 0f }
                assertEquals(2, account.rounds)

                runBlocking { initial.snapTo(.65f) }
                scenario.onActivity { model.toggleSelection("test-note") }
                waitFor { indicator.get() == null }
                scenario.onActivity { model.cancelSelection() }
                waitFor { indicator.get() != null && indicator.get() !== initial }
                val restored = checkNotNull(indicator.get())
                assertEquals(0f, restored.distanceFraction, 0f)
                runBlocking { restored.snapTo(.65f) }
                scenario.onActivity { model.switchProfile("account-b") }
                waitFor { account.active == "account-b" && indicator.get() != null && indicator.get() !== restored }
                assertEquals(0f, checkNotNull(indicator.get()).distanceFraction, 0f)
                assertEquals(2, account.rounds)
            }
        } finally {
            instrumentation.runOnMainSync { store.clear() }
        }
    }

    @Test fun accountImportShowsDestinationAndOfflineEditorKeepsStatusDetails() {
        val app = ApplicationProvider.getApplicationContext<MemoApplication>()
        val store = ViewModelStore()
        lateinit var model: MemoModel
        val original = PresentationStore(app).preferences
        val offline = "Offline · Keep editing locally"
        try {
            ActivityScenario.launch(MainActivity::class.java).use { scenario ->
                scenario.onActivity { activity ->
                    model = MemoModel(app, Accounts(firstAccountSync = "offline"))
                    store.put("offline-editor", model)
                    activity.presentation.update(DisplayPreferences("en", "light", "Asia/Shanghai"))
                    activity.setContent {
                        MemoPresentation(activity.presentation) {
                            MemoScreen(model, onLink = {})
                        }
                    }
                }
                waitFor { !model.busy && model.state.optJSONObject("sync")?.optString("state") == "offline" }
                assertNull(node(offline))
                click("More")
                click("Import note")
                waitFor { node("Choose file") != null }
                assertNotNull(node("Import note"))
                assertNotNull(node("account-a · https://fixture.invalid"))
                assertNotNull(node("Choose one UTF-8 Markdown (.md) file at a time."))
                assertNotNull(node("After import, the note will sync to the other devices on this account."))
                click("Cancel")
                scenario.onActivity { model.newNote() }
                waitFor { model.editorOpen && node(offline) != null && node("Draft") != null }
                scenario.onActivity { model.open(JSONObject().put("id", "fixture-note")) }
                waitFor { model.selected?.optString("id") == "fixture-note" && node("Draft") == null }
                assertNull(node("On this device"))
                click(offline)
                waitFor { node("Space settings") != null && node(offline) != null && node("On this device") != null }
            }
        } finally {
            instrumentation.runOnMainSync {
                store.clear()
                PresentationStore(app).update(original)
            }
        }
    }

    @Test fun losingDefaultNetworkShowsEditorNoticeBeforeAnySyncAttempt() {
        val app = ApplicationProvider.getApplicationContext<MemoApplication>()
        val store = ViewModelStore()
        val internetRoute = mutableStateOf(true)
        lateinit var model: MemoModel
        val original = PresentationStore(app).preferences
        val offline = "Offline · Keep editing locally"
        try {
            ActivityScenario.launch(MainActivity::class.java).use { scenario ->
                scenario.onActivity { activity ->
                    model = MemoModel(app, Accounts(firstAccountSync = "pending"))
                    store.put("network-editor", model)
                    activity.presentation.update(DisplayPreferences("en", "light", "Asia/Shanghai"))
                    activity.setContent {
                        MemoPresentation(activity.presentation) {
                            MemoScreen(model, onLink = {}, deviceHasInternetRoute = internetRoute.value)
                        }
                    }
                }
                waitFor { !model.busy && model.state.optJSONObject("sync")?.optString("state") == "pending" }
                scenario.onActivity { model.newNote() }
                waitFor { model.editorOpen && node("Draft") != null }
                assertNull(node(offline))
                scenario.onActivity { internetRoute.value = false }
                waitFor { node(offline) != null }
                click(offline)
                waitFor { node("On this device") != null }
                assertEquals("pending", model.state.optJSONObject("sync")?.optString("state"))
                click("Close")
                scenario.onActivity { internetRoute.value = true }
                waitFor { node(offline) == null }
            }
        } finally {
            instrumentation.runOnMainSync {
                store.clear()
                PresentationStore(app).update(original)
            }
        }
    }

    @Test fun savedAccountsKeepLoginCollapsedAndChangingSpaceAbandonsReauthentication() {
        val app = ApplicationProvider.getApplicationContext<MemoApplication>()
        val store = ViewModelStore()
        lateinit var model: MemoModel
        val original = PresentationStore(app).preferences
        try {
            ActivityScenario.launch(MainActivity::class.java).use { scenario ->
                scenario.onActivity { activity ->
                    model = MemoModel(app, Accounts())
                    store.put("account-ui", model)
                    activity.presentation.update(DisplayPreferences("en", "light", "Asia/Shanghai"))
                    activity.setContent {
                        MemoPresentation(activity.presentation) {
                            AccountSettings(model, "spaces", onClose = {})
                        }
                    }
                }
                waitFor { node("Add account") != null && node("Sign in again") != null }
                assertNull("Saved accounts must not expose a duplicate login form", node("Server address"))
                click("Sign in again")
                waitFor { node("Server address") != null }
                scenario.onActivity { model.switchProfile("account-b") }
                waitFor { !model.busy && model.state.getJSONObject("profile").getString("id") == "account-b" }
                waitFor { node("Server address") == null && node("Sign in again") == null }
                assertNotNull(node("Add account"))
                click("Add account")
                waitFor { node("Server address") != null }
                click("Close")
                waitFor { node("Server address") == null }
                assertEquals("account-b", model.state.getJSONObject("profile").getString("id"))
            }
        } finally {
            instrumentation.runOnMainSync {
                store.clear()
                PresentationStore(app).update(original)
            }
        }
    }
}
