package app.djhx.memo

import android.app.AlertDialog
import android.net.Uri
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.lifecycle.lifecycleScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext
import org.json.JSONObject
import uniffi.djhx_memo_core.CoreException
import java.io.IOException
import kotlin.coroutines.resume

internal val LocalPreferenceFiles = staticCompositionLocalOf<PreferenceFiles?> { null }
private const val MAX_PREFERENCES = 64 * 1024

/** Called only after native validation. Keep the warning bound to the bytes the user confirms. */
internal fun MainActivity.downloadWarning(document: ByteArray?): String {
    if (document == null) return ""
    val updates = JSONObject(document.decodeToString()).optJSONObject("updates")
    return if (updates?.optBoolean("auto_check") == true && updates.optString("download_policy") == "any") {
        "\n\n" + getString(R.string.update_import_warning)
    } else {
        ""
    }
}

/** The activity owns the pickers; their results do not depend on the selected settings tab. */
internal class PreferenceFiles(
    private val activity: MainActivity,
    private val show: (Int) -> Unit,
) {
    var busy by mutableStateOf(false)
        private set

    private val importer = activity.registerForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        receive(uri, ::offerImport)
    }
    private val exporter =
        activity.registerForActivityResult(ActivityResultContracts.CreateDocument("application/json")) { uri ->
            receive(uri, ::writeExport)
        }

    fun pickImport() = launchPicker { importer.launch(arrayOf("application/json", "text/plain")) }

    fun pickExport() = launchPicker { exporter.launch("djhx-memo-preferences.json") }

    private fun launchPicker(launch: () -> Unit) {
        if (busy) return
        busy = true
        try {
            launch()
        } catch (_: android.content.ActivityNotFoundException) {
            busy = false
            show(R.string.preferences_storage_failed)
        } catch (_: SecurityException) {
            busy = false
            show(R.string.preferences_storage_failed)
        }
    }

    private fun receive(uri: Uri?, action: suspend (Uri) -> Unit) {
        if (uri == null) {
            busy = false
            return
        }
        perform { action(uri) }
    }

    private fun perform(action: suspend () -> Unit) {
        busy = true
        activity.lifecycleScope.launch {
            val app = activity.application as MemoApplication
            if (app.updates.installing || !app.updateExclusion.enterStorage()) {
                busy = false
                show(R.string.preferences_busy)
                return@launch
            }
            try {
                action()
            } catch (_: IOException) {
                show(R.string.preferences_storage_failed)
            } catch (_: SecurityException) {
                show(R.string.preferences_storage_failed)
            } catch (error: CoreException) {
                show(
                    when (error) {
                        is CoreException.PreferencesFormat, is CoreException.PreferencesVersion -> R.string.preferences_invalid
                        is CoreException.PreferencesLimit -> R.string.preferences_limit
                        is CoreException.PreferencesBusy -> R.string.preferences_busy
                        else -> R.string.preferences_storage_failed
                    }
                )
            } finally {
                app.updateExclusion.leaveStorage()
                busy = false
            }
        }
    }

    private suspend fun offerImport(uri: Uri) {
        val bytes = withContext(Dispatchers.IO) {
            readDocument(uri).also { activity.presentation.validateDocument(it) }
        }
        if (confirmImport(bytes)) importSnapshot(bytes)
    }

    private suspend fun confirmImport(bytes: ByteArray): Boolean = suspendCancellableCoroutine { continuation ->
        val dialog = AlertDialog.Builder(activity)
            .setMessage(activity.getString(R.string.preferences_confirm_import) + activity.downloadWarning(bytes))
            .setNegativeButton(android.R.string.cancel, null)
            .setPositiveButton(android.R.string.ok) { _, _ ->
                if (continuation.isActive) continuation.resume(true)
            }
            .create()
        dialog.setOnDismissListener {
            if (continuation.isActive) continuation.resume(false)
        }
        continuation.invokeOnCancellation { activity.runOnUiThread { dialog.dismiss() } }
        dialog.show()
    }

    private suspend fun importSnapshot(bytes: ByteArray) {
        val updates = (activity.application as MemoApplication).updates
        val display = withContext(Dispatchers.IO) { updates.importPreferences(bytes) }
        activity.presentation.applyImported(display)
        updates.preferencesImported()
        show(R.string.preferences_imported)
    }

    private suspend fun writeExport(uri: Uri) {
        withContext(Dispatchers.IO) {
            val bytes = activity.presentation.exportDocument()
            // ACTION_CREATE_DOCUMENT requests a new URI. Also refuse a provider
            // result if it already contains data.
            if (readDocument(uri).isNotEmpty()) throw IOException("Output exists")
            writeDocument(uri, bytes)
            if (!readDocument(uri).contentEquals(bytes)) throw IOException("Output verification failed")
        }
        show(R.string.preferences_exported)
    }

    private fun readDocument(uri: Uri): ByteArray {
        val source = uri.takeIf { it.scheme == "content" }?.let(activity.contentResolver::openInputStream)
            ?: throw IOException("Input unavailable")
        return source.use { input ->
            val bytes = ByteArray(MAX_PREFERENCES + 1)
            var offset = 0
            while (offset < bytes.size) {
                val count = input.read(bytes, offset, bytes.size - offset)
                if (count < 0) break
                if (count == 0) throw IOException("Document could not be read")
                offset += count
            }
            bytes.copyOf(offset)
        }
    }

    private fun writeDocument(uri: Uri, bytes: ByteArray) {
        val output = activity.contentResolver.openOutputStream(uri, "w") ?: throw IOException("Output unavailable")
        output.use { it.write(bytes) }
    }
}
