package app.djhx.memo

import android.os.SystemClock
import android.view.accessibility.AccessibilityNodeInfo
import androidx.activity.compose.setContent
import androidx.lifecycle.ViewModelStore
import androidx.test.core.app.ActivityScenario
import androidx.test.core.app.ApplicationProvider
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith

/** Actual Compose confirmation, legacy-server capability and unknown-result presentation. */
@RunWith(AndroidJUnit4::class)
class DeviceRecordUiTest {
    private class Fixture(val fail: Boolean) : CoreBridge {
        var removed = false
        private val profile = JSONObject().put(
            "id",
            "fixture"
        ).put(
            "kind",
            "account"
        ).put(
            "username",
            "fixture"
        ).put("label", "Synthetic account").put("server_url", "https://fixture.invalid").put("read_only", false)
        override suspend fun call(action: String, vararg fields: Pair<String, Any?>): Any = when (action) {
            "state" -> JSONObject().put(
                "profile",
                profile
            ).put(
                "profiles",
                JSONArray().put(profile)
            ).put(
                "event_seq",
                "fixture"
            ).put(
                "redirects",
                JSONObject()
            ).put("credential_persistent", true).put("sync", JSONObject().put("state", "synced"))
            "list" -> JSONArray()
            "devices" -> JSONArray().apply {
                put(JSONObject().put("id", "legacy").put("name", "Legacy revoked").put("revoked_at", "stamp"))
                if (!removed) {
                    put(
                        JSONObject().put(
                            "id",
                            "target"
                        ).put("name", "Removable fixture").put("revoked_at", "stamp").put("can_remove", true)
                    )
                }
            }
            "forget_device" -> {
                assertEquals("fixture", fields.toMap()["profile_id"])
                assertEquals("target", fields.toMap()["id"])
                if (fail) throw CoreFailure("NETWORK_UNAVAILABLE", "")
                removed = true
                JSONObject().put("forgotten", true)
            }
            else -> error("Unexpected device fixture action: $action")
        }
    }
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private fun nodes(label: String): List<AccessibilityNodeInfo> {
        val found = mutableListOf<AccessibilityNodeInfo>()
        fun visit(node: AccessibilityNodeInfo) {
            if (node.text?.toString() == label || node.contentDescription?.toString() == label) found += node
            for (i in 0 until node.childCount) node.getChild(i)?.let(::visit)
        }
        instrumentation.uiAutomation.rootInActiveWindow?.let(::visit)
        return found
    }
    private fun waitFor(condition: () -> Boolean) {
        val until = SystemClock.elapsedRealtime() + 10000
        while (!condition() && SystemClock.elapsedRealtime() < until) SystemClock.sleep(50)
        assertTrue("Device UI did not settle", condition())
    }
    private fun click(label: String) {
        waitFor { nodes(label).isNotEmpty() }
        var node = nodes(label).last()
        while (!node.isClickable && node.parent != null) node = node.parent
        assertTrue(node.performAction(AccessibilityNodeInfo.ACTION_CLICK))
    }
    private fun exercise(fail: Boolean) {
        val app = ApplicationProvider.getApplicationContext<MemoApplication>()
        val store = ViewModelStore()
        val original = PresentationStore(app).preferences
        val fixture = Fixture(fail)
        lateinit var model: MemoModel
        try {
            ActivityScenario.launch(MainActivity::class.java).use { scenario ->
                scenario.onActivity { activity ->
                    model = MemoModel(app, fixture)
                    store.put("device-ui", model)
                    activity.presentation.update(DisplayPreferences("en", "light", "Asia/Shanghai"))
                    activity.setContent {
                        MemoPresentation(
                            activity.presentation
                        ) { AccountSettings(model, "devices", onClose = {}) }
                    }
                }
                waitFor { nodes("Removable fixture").isNotEmpty() && !model.devicesLoading }
                assertEquals(1, nodes("Remove record").size)
                click("Remove record")
                waitFor {
                    nodes(
                        "Remove this revoked device record? Notes on the device remain. Signing in again makes it visible."
                    ).isNotEmpty()
                }
                click("Remove record")
                if (fail) {
                    waitFor { model.forgetError != null && !model.revoking }
                    assertFalse(fixture.removed)
                    assertTrue(model.devices.any { it.optString("name") == "Removable fixture" })
                    waitFor { nodes("Could not remove the device record. Refresh and retry.").isNotEmpty() }
                } else {
                    waitFor { fixture.removed && nodes("Removable fixture").isEmpty() }
                }
                assertTrue(model.devices.any { it.optString("name") == "Legacy revoked" })
            }
        } finally {
            instrumentation.runOnMainSync {
                store.clear()
                PresentationStore(app).update(original)
            }
        }
    }

    @Test fun confirmationRemovesOnlySupportedRevokedRecord() = exercise(false)

    @Test fun unknownNetworkResultKeepsTheRecordForRetry() = exercise(true)
}
