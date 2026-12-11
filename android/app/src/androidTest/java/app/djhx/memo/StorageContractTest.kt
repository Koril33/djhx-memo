package app.djhx.memo

import android.database.sqlite.SQLiteDatabase
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import kotlinx.coroutines.runBlocking
import org.json.JSONObject
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import uniffi.djhx_memo_core.NativePreferences
import uniffi.djhx_memo_core.inspectStorage
import java.io.File
import java.util.UUID

@RunWith(AndroidJUnit4::class)
class StorageContractTest {
    @Test fun nativeDatasetAndPreferencesUseSeparatePrivateRoots() = runBlocking {
        val app = InstrumentationRegistry.getInstrumentation().targetContext.applicationContext as MemoApplication
        val state = app.gateway.obj("state")
        val paths = app.storagePaths
        val root = File(paths.data)
        val storage = JSONObject(root.resolve("storage.json").readText())
        val registry = JSONObject(root.resolve("profiles.json").readText())
        val dataset = storage.getString("dataset_id")
        assertEquals(dataset, registry.getString("dataset_id"))
        assertEquals(dataset, UUID.fromString(dataset).toString())
        val entry = registry.getJSONArray("profiles").objects().single { it.getString("kind") == "local" }
        val local = entry.getString("id")
        assertEquals(local, UUID.fromString(local).toString())
        assertFalse(entry.has("device_id"))
        assertFalse(registry.has("selected"))
        assertTrue(state.getJSONArray("profiles").objects().any { it.getString("id") == local })
        val space = root.resolve("spaces/$local")
        assertTrue(space.resolve("attachments").isDirectory)
        SQLiteDatabase.openDatabase(
            space.resolve("notes.sqlite").absolutePath,
            null,
            SQLiteDatabase.OPEN_READONLY,
        ).use { db ->
            db.rawQuery("SELECT dataset_id, profile_id, kind FROM storage_identity", null).use { row ->
                assertTrue(row.moveToFirst())
                assertEquals(dataset, row.getString(0))
                assertEquals(local, row.getString(1))
                assertEquals("local", row.getString(2))
            }
        }
        val device = File(paths.state).resolve("device-state.json")
        assertEquals(dataset, JSONObject(device.readText()).getString("selected_dataset_id"))
        assertTrue(inspectStorage(paths, app.packageName, BuildConfig.DEBUG).registryValid)
        val anchor = File(paths.state).resolve("bootstrap/replay-anchor.json")
        val originalAnchor = anchor.readBytes()
        val originalDevice = device.readBytes()
        NativePreferences(paths).use { preferences ->
            val original = preferences.exportDocument()
            try {
                val replacement = JSONObject(original.decodeToString()).put("language", "zh-CN")
                val actual = app.updates.importPreferences(replacement.toString().encodeToByteArray())
                assertEquals("zh-CN", actual.language)
                assertEquals("zh-CN", preferences.presentation().language)
                assertArrayEquals(originalAnchor, anchor.readBytes())
                assertArrayEquals(originalDevice, device.readBytes())
            } finally {
                app.updates.importPreferences(original)
            }
        }
    }
}
