package app.djhx.memo

import android.app.Activity
import android.content.Intent
import android.net.Uri
import android.os.SystemClock
import android.provider.DocumentsContract
import android.view.accessibility.AccessibilityNodeInfo
import androidx.activity.result.contract.ActivityResultContracts
import androidx.test.core.app.ActivityScenario
import androidx.test.core.app.ApplicationProvider
import androidx.test.platform.app.InstrumentationRegistry
import org.json.JSONObject
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import uniffi.djhx_memo_core.privateBackupStaging
import java.io.File
import java.util.UUID
import java.util.concurrent.atomic.AtomicReference

/** Opt-in real DocumentsUI round trip, restricted to a uniquely named synthetic folder. */
class ScheduledBackupSafTest {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val app = ApplicationProvider.getApplicationContext<MemoApplication>()

    @Test
    fun unauthorizedUriAndBackupSecretGroupAreIndependent() {
        val tree = DocumentsContract.buildTreeDocumentUri(
            "com.android.externalstorage.documents",
            "primary:Documents/memo-unauthorized-" + UUID.randomUUID(),
        )
        assertFalse(verifyPersistentBackupTarget(app, tree))
        val reference = "fixture:" + UUID.randomUUID()
        val login = KeystoreCredentials(app)
        val backups = KeystoreCredentials.backupSecrets(app)
        try {
            assertTrue(login.save(reference, "synthetic account credential"))
            assertTrue(backups.save(reference, "synthetic backup passphrase"))
            assertTrue(login.load(reference) == "synthetic account credential")
            assertTrue(backups.load(reference) == "synthetic backup passphrase")
            backups.remove(reference)
            assertTrue(backups.load(reference) == null)
            assertTrue(login.load(reference) == "synthetic account credential")
        } finally {
            backups.remove(reference)
            login.remove(reference)
        }
    }

    @Test
    fun verifiesAndRevokesPersistedBackupTreeWithExactOutputIdentity() {
        assumeTrue(InstrumentationRegistry.getArguments().getString("nativeScheduledBackupSaf") == "1")
        val folder = "djhx-scheduled-fixture-" + UUID.randomUUID()
        val shared = "/sdcard/Documents/" + folder
        shell("mkdir -p " + shared)
        val staging = File(app.cacheDir, folder)
        privateBackupStaging(staging.absolutePath)
        val source = File(staging, "fixture")
        val bytes = "Synthetic scheduled document\n".toByteArray()
        source.writeBytes(bytes)
        var grant: Uri? = null
        var document: Uri? = null
        try {
            val tree = chooseSyntheticTree(folder)
            grant = tree
            assertTrue(verifyPersistentBackupTarget(app, tree))
            assertTrue(tree in persistentBackupTargets(app))
            val backupId = UUID.randomUUID().toString()
            SafScheduledBackupTarget(app, tree, staging) { true }.use { target ->
                val output = checkNotNull(target.reserve(backupId, false))
                document = Uri.parse(JSONObject(output.locationJson).getString("uri"))
                assertTrue(target.publish(output, source.absolutePath))
                val readback = checkNotNull(target.reopen(output))
                assertArrayEquals(bytes, readback.readChunk(4096u))
                assertTrue(readback.readChunk(4096u)?.isEmpty() == true)
                assertFalse(target.publish(output, source.absolutePath))
                assertTrue(target.reopen(output.copy(providerIdentity = "different")) == null)
            }
        } finally {
            document?.let { exact -> DocumentsContract.deleteDocument(app.contentResolver, exact) }
            grant?.let { tree ->
                revokeBackupTarget(app, tree)
                assertFalse(tree in persistentBackupTargets(app))
                assertFalse(verifyPersistentBackupTarget(app, tree))
            }
            source.delete()
            staging.delete()
            shell("rmdir " + shared)
        }
    }

    private fun chooseSyntheticTree(folder: String): Uri {
        val response = AtomicReference<Intent>()
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            scenario.onActivity { activity ->
                val launcher = activity.activityResultRegistry.register(
                    "scheduled-backup-fixture",
                    ActivityResultContracts.StartActivityForResult(),
                ) { result ->
                    if (result.resultCode == Activity.RESULT_OK) response.set(result.data)
                }
                val document = DocumentsContract.buildDocumentUri(
                    "com.android.externalstorage.documents",
                    "primary:Documents/" + folder,
                )
                launcher.launch(backupDirectoryPickerIntent().putExtra(DocumentsContract.EXTRA_INITIAL_URI, document))
            }
            click("Use this folder")
            click("Allow")
            waitFor { response.get() != null }
            val picked = checkNotNull(response.get())
            val tree = checkNotNull(picked.data)
            assertTrue(DocumentsContract.getTreeDocumentId(tree) == "primary:Documents/" + folder)
            return authorizeBackupTarget(app, picked)
        }
    }

    private fun click(label: String) {
        var target: AccessibilityNodeInfo? = null
        waitFor {
            val root = instrumentation.uiAutomation.rootInActiveWindow
            target = root?.findAccessibilityNodeInfosByText(label)
                ?.firstOrNull { it.text?.toString()?.equals(label, true) == true }
            target != null
        }
        var node = checkNotNull(target)
        while (!node.isClickable && node.parent != null) node = node.parent
        assertTrue(node.performAction(AccessibilityNodeInfo.ACTION_CLICK))
    }

    private fun waitFor(condition: () -> Boolean) {
        val deadline = SystemClock.elapsedRealtime() + 20000
        while (!condition() && SystemClock.elapsedRealtime() < deadline) SystemClock.sleep(100)
        assertTrue("DocumentsUI did not settle", condition())
    }

    private fun shell(command: String) {
        val descriptor = instrumentation.uiAutomation.executeShellCommand(command)
        android.os.ParcelFileDescriptor.AutoCloseInputStream(descriptor).use { it.readBytes() }
    }
}
