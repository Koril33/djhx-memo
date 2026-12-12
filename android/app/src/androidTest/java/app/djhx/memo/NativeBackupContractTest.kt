package app.djhx.memo

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith
import uniffi.djhx_memo_core.BackupCancellation
import uniffi.djhx_memo_core.MemoApp
import uniffi.djhx_memo_core.RestoreDestination
import uniffi.djhx_memo_core.StoragePaths
import uniffi.djhx_memo_core.nativeDatasetChoices
import uniffi.djhx_memo_core.nativeLocationsRevision
import uniffi.djhx_memo_core.privateBackupStaging
import uniffi.djhx_memo_core.verifyNativeBackup
import java.io.File
import java.util.UUID

@RunWith(AndroidJUnit4::class)
class NativeBackupContractTest {
    @Test fun validatesImportedPlainAndEncryptedFixtures() {
        assumeTrue(InstrumentationRegistry.getArguments().getString("nativeCrossPlatformBackup") == "1")
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val work = File(context.cacheDir, "interop-work")
        privateBackupStaging(work.absolutePath)
        val plain = File(context.cacheDir, "interop.djhx-backup.zip")
        val encrypted = File(context.cacheDir, "interop.djhx-backup.zip.age")
        val password = File(context.cacheDir, "interop.fixture-secret").readText()
        BackupCancellation().use { cancel ->
            val first = verifyNativeBackup(plain.absolutePath, work.absolutePath, null, cancel).use {
                JSONObject(it.reportJson())
            }
            val second = verifyNativeBackup(encrypted.absolutePath, work.absolutePath, password, cancel).use {
                JSONObject(it.reportJson())
            }
            assertEquals("complete", first.getString("completeness"))
            assertEquals("complete", second.getString("completeness"))
            assertEquals(first.getString("dataset_id"), second.getString("dataset_id"))
            assertEquals(first.getJSONArray("profiles").toString(), second.getJSONArray("profiles").toString())
        }
    }

    @Test fun encryptedArchiveValidatesAndRestoresInSeparatePrivateDataset() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val root = File(context.cacheDir, "restore-test-${UUID.randomUUID()}")
        val work = root.resolve("backup-work")
        privateBackupStaging(root.absolutePath)
        privateBackupStaging(work.absolutePath)
        val cache = root.resolve("cache")
        privateBackupStaging(cache.absolutePath)
        val paths = StoragePaths(
            root.resolve("data").absolutePath,
            root.resolve("config").absolutePath,
            root.resolve("state").absolutePath,
            cache.absolutePath,
        )
        fun open() = MemoApp.openNative(paths, context.packageName, KeystoreCredentials(context), false)
        val archive = root.resolve("backup.djhx-backup.zip.age")
        val fixturePassphrase = "備忘録 synthetic passphrase fixture"
        val fixture = "This note exists only in the isolated backup test."
        lateinit var original: String
        lateinit var restored: String
        lateinit var saved: String
        val cancel = BackupCancellation()
        try {
            open().use { app ->
                original = nativeDatasetChoices(paths, context.packageName).single().datasetId
                val created = JSONObject(
                    app.invoke(
                        JSONObject().put("action", "create")
                            .put("content", fixture).put("request_id", UUID.randomUUID().toString()).toString()
                    )
                )
                assertTrue(created.getBoolean("ok"))
                saved = created.getJSONObject("data").getString("id")
                val backupId = app.writeNativeBackup(
                    null,
                    work.absolutePath,
                    archive.absolutePath,
                    false,
                    fixturePassphrase,
                    cancel
                )
                verifyNativeBackup(archive.absolutePath, work.absolutePath, fixturePassphrase, cancel).use { verified ->
                    assertEquals(backupId, JSONObject(verified.reportJson()).getString("backup_id"))
                    archive.writeText("changed external source")
                    val target = RestoreDestination(
                        paths,
                        context.packageName,
                        root.resolve("datasets").absolutePath,
                        nativeLocationsRevision(paths, context.packageName),
                        false,
                        false,
                        false,
                    )
                    restored = app.restoreNativeBackup(verified, target, cancel)
                }
                assertNotEquals(original, restored)
                val registered = nativeDatasetChoices(paths, context.packageName)
                assertEquals(original, registered.single { it.active }.datasetId)
                assertTrue(registered.any { it.datasetId == restored && !it.active })
                app.activateSavedDataset(
                    paths,
                    context.packageName,
                    nativeLocationsRevision(paths, context.packageName),
                    restored,
                    false
                )
            }
            open().use { app ->
                assertEquals(restored, nativeDatasetChoices(paths, context.packageName).single { it.active }.datasetId)
                val note = JSONObject(app.invoke(JSONObject().put("action", "get").put("id", saved).toString()))
                assertEquals(fixture, note.getJSONObject("data").getString("content"))
            }
        } finally {
            cancel.destroy()
            root.deleteRecursively()
        }
    }
}
