package app.djhx.memo

import android.app.AlertDialog
import android.net.Uri
import android.text.InputFilter
import android.text.InputType
import android.widget.EditText
import android.widget.LinearLayout
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.material3.Checkbox
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.lifecycleScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext
import org.json.JSONObject
import uniffi.djhx_memo_core.BackupCancellation
import uniffi.djhx_memo_core.BackupException
import uniffi.djhx_memo_core.NativePreferences
import uniffi.djhx_memo_core.NativeVerifiedBackup
import uniffi.djhx_memo_core.RestoreDestination
import uniffi.djhx_memo_core.nativeDatasetChoices
import uniffi.djhx_memo_core.nativeLocationsRevision
import uniffi.djhx_memo_core.verifyNativeBackup
import java.io.File
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import java.security.MessageDigest
import java.util.UUID
import kotlin.coroutines.resume

internal val LocalBackupFiles = staticCompositionLocalOf<BackupFiles?> { null }
private const val BACKUP_BYTES = 64L * 1024 * 1024 * 1024 + 17L * 1024 * 1024

/** Activity-owned SAF capabilities and native password entry. */
internal class BackupFiles(
    private val activity: MainActivity,
    private val flush: suspend () -> Boolean,
    private val activate: suspend (String, String) -> Boolean,
    private val show: (Int) -> Unit,
) {
    private val app get() = activity.application as MemoApplication
    private data class Export(val includePreferences: Boolean, val passphrase: String?, val incomplete: Boolean)
    private data class Import(val restore: Boolean, val preferences: Boolean)
    private var export: Export? = null
    private var restore: Import? = null
    private var running: BackupCancellation? = null
    var cancellable by mutableStateOf(false)
        private set
    var busy by mutableStateOf(false)
        private set
    private val output = activity.registerForActivityResult(
        ActivityResultContracts.CreateDocument("application/octet-stream")
    ) { uri ->
        val selection = export
        export = null
        if (uri != null && selection != null) perform { write(uri, selection) } else busy = false
    }
    private val input = activity.registerForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        val shouldRestore = restore
        restore = null
        if (uri != null && shouldRestore != null) perform { read(uri, shouldRestore) } else busy = false
    }

    fun chooseExport(encrypted: Boolean, includePreferences: Boolean, allowIncomplete: Boolean) {
        if (busy) return
        perform {
            val passphrase = if (encrypted) password(confirm = true) ?: return@perform else null
            export = Export(includePreferences, passphrase, allowIncomplete)
            output.launch(if (encrypted) "memo.djhx-backup.zip.age" else "memo.djhx-backup.zip")
        }
    }

    fun chooseInput(shouldRestore: Boolean, includePreferences: Boolean = false) {
        if (busy) return
        perform {
            restore = Import(shouldRestore, includePreferences)
            input.launch(arrayOf("application/zip", "application/octet-stream", "*/*"))
        }
    }

    fun chooseDataset() {
        if (busy) return
        perform {
            val (revision, choices) = withContext(Dispatchers.IO) {
                nativeLocationsRevision(app.storagePaths, app.packageName) to
                    nativeDatasetChoices(app.storagePaths, app.packageName).filterNot { it.active }
            }
            if (choices.isEmpty()) {
                notice(activity.getString(R.string.backup_no_other_dataset))
                return@perform
            }
            val dialog = AlertDialog.Builder(activity).setTitle(R.string.backup_switch_dataset)
                .setItems(choices.map { it.displayPath }.toTypedArray()) { _, index ->
                    val choice = choices[index]
                    perform {
                        if (confirmRestore(
                                activity.getString(R.string.backup_switch_confirm, choice.displayPath),
                                switching = true
                            )
                        ) {
                            if (activate(choice.datasetId, revision)) show(R.string.backup_dataset_switched)
                        }
                    }
                }
                .setNegativeButton(android.R.string.cancel, null)
                .create()
            dialog.show()
        }
    }

    fun cancel() {
        running?.request()
        cancellable = false
    }

    private suspend fun job(action: suspend (BackupCancellation) -> Unit) {
        BackupCancellation().use { cancel ->
            running = cancel
            cancellable = true
            try {
                action(cancel)
            } finally {
                running = null
                cancellable = false
            }
        }
    }

    private fun perform(action: suspend () -> Unit) {
        busy = true
        activity.lifecycleScope.launch {
            if (app.updates.installing || !app.updateExclusion.enterStorage()) {
                busy = false
                show(R.string.preferences_busy)
                return@launch
            }
            try {
                action()
            } catch (_: IOException) {
                show(R.string.backup_failed)
            } catch (_: SecurityException) {
                export = null
                restore = null
                show(R.string.backup_failed)
            } catch (_: android.content.ActivityNotFoundException) {
                export = null
                restore = null
                show(R.string.backup_failed)
            } catch (_: BackupException) {
                show(R.string.backup_failed)
            } catch (_: uniffi.djhx_memo_core.CoreException) {
                show(R.string.backup_failed)
            } finally {
                app.updateExclusion.leaveStorage()
                busy = export != null || restore != null
            }
        }
    }

    private fun staging(): File = File(app.cacheDir, "backup-work").also {
        uniffi.djhx_memo_core.privateBackupStaging(it.absolutePath)
    }

    private suspend fun write(uri: Uri, options: Export) {
        if (!flush()) return
        job { cancel ->
            withContext(Dispatchers.IO) {
                val directory = staging()
                val archive = File(directory, "output-${UUID.randomUUID()}")
                try {
                    val preferences = if (options.includePreferences) NativePreferences(app.storagePaths) else null
                    preferences.use {
                        app.gateway.writeBackup(it, directory, archive, options.incomplete, options.passphrase, cancel)
                    }
                    publishBackupDocument(activity.contentResolver, uri, archive, cancel::requested)
                } finally {
                    archive.delete()
                }
            }
        }
        show(R.string.backup_written)
    }

    private suspend fun read(uri: Uri, options: Import) {
        val directory = withContext(Dispatchers.IO) { staging() }
        val selected = File(directory, "input-${UUID.randomUUID()}")
        job { cancel ->
            try {
                withContext(Dispatchers.IO) {
                    openBackupSource(
                        activity.contentResolver,
                        uri
                    ).use { source -> selected.outputStream().use { stream(source, it, cancel::requested) } }
                }
                val verify: suspend (String?) -> NativeVerifiedBackup = { secret ->
                    withContext(
                        Dispatchers.IO
                    ) { verifyNativeBackup(selected.absolutePath, directory.absolutePath, secret, cancel) }
                }
                val verified = try {
                    verify(null)
                } catch (_: BackupException.Secret) {
                    val passphrase = password(confirm = false) ?: return@job
                    verify(passphrase)
                }
                verified.use {
                    val details = JSONObject(verified.reportJson())
                    val spaces = details.getJSONArray("profiles").length()
                    val missing = details.getString("missing_count")
                    val summary = activity.getString(R.string.backup_report, spaces, missing)
                    if (!options.restore) {
                        notice(summary)
                    } else {
                        val revision =
                            withContext(Dispatchers.IO) { nativeLocationsRevision(app.storagePaths, app.packageName) }
                        val preferences = if (options.preferences) {
                            withContext(Dispatchers.IO) { verified.preferencesDocument() }
                        } else {
                            null
                        }
                        if (confirmRestore(summary + activity.downloadWarning(preferences)) && flush()) {
                            val target = RestoreDestination(
                                defaults = app.storagePaths,
                                applicationId = app.packageName,
                                parent = File(app.filesDir, "datasets").absolutePath,
                                expectedRevision = revision,
                                activate = false,
                                allowIncomplete = details.getString("completeness") == "incomplete",
                                allowInsecureHttp = BuildConfig.DEBUG,
                            )
                            app.gateway.restoreBackup(verified, target, cancel)
                            show(R.string.backup_restored)
                            if (preferences != null) applyPreferences(preferences)
                        }
                    }
                }
            } finally {
                withContext(Dispatchers.IO + kotlinx.coroutines.NonCancellable) { selected.delete() }
            }
        }
    }

    private suspend fun applyPreferences(bytes: ByteArray) {
        try {
            val display = withContext(Dispatchers.IO) { app.updates.importPreferences(bytes) }
            activity.presentation.applyImported(display)
            app.updates.preferencesImported()
        } catch (_: uniffi.djhx_memo_core.CoreException) {
            show(R.string.backup_restored_preferences_pending)
        }
    }

    private fun notice(text: String) {
        AlertDialog.Builder(activity).setMessage(text).setPositiveButton(android.R.string.ok, null).show()
    }

    private suspend fun confirmRestore(summary: String, switching: Boolean = false): Boolean = suspendCancellableCoroutine { continuation ->
        val dialog = AlertDialog.Builder(activity)
            .setTitle(if (switching) R.string.backup_switch_dataset else R.string.backup_restore)
            .setMessage(
                if (switching) summary else "$summary\n\n${activity.getString(R.string.backup_confirm_restore)}"
            )
            .setNegativeButton(android.R.string.cancel, null)
            .setPositiveButton(android.R.string.ok) { _, _ ->
                if (continuation.isActive) continuation.resume(true)
            }
            .create()
        dialog.setOnDismissListener { if (continuation.isActive) continuation.resume(false) }
        continuation.invokeOnCancellation { activity.runOnUiThread { dialog.dismiss() } }
        dialog.show()
    }

    private suspend fun password(confirm: Boolean): String? = suspendCancellableCoroutine { continuation ->
        val fields = LinearLayout(activity).apply { orientation = LinearLayout.VERTICAL }
        fun field(hintRes: Int) = EditText(activity).apply {
            hint = activity.getString(hintRes)
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_PASSWORD
            filters = arrayOf(InputFilter.LengthFilter(1025))
            importantForAutofill = android.view.View.IMPORTANT_FOR_AUTOFILL_NO
            fields.addView(this)
        }
        val primary = field(R.string.backup_password)
        val second = if (confirm) field(R.string.backup_repeat_password) else null
        val dialog = AlertDialog.Builder(activity).setTitle(R.string.backup_password).setView(fields)
            .setNegativeButton(android.R.string.cancel, null).setPositiveButton(android.R.string.ok, null).create()
        dialog.setOnDismissListener {
            primary.text.clear()
            second?.text?.clear()
            if (continuation.isActive) continuation.resume(null)
        }
        continuation.invokeOnCancellation { activity.runOnUiThread { dialog.dismiss() } }
        dialog.show()
        dialog.getButton(AlertDialog.BUTTON_POSITIVE).setOnClickListener {
            val password = primary.text.toString()
            if (password.toByteArray(Charsets.UTF_8).size !in 12..1024 || (second != null && second.text.toString() != password)) {
                primary.error = activity.getString(R.string.backup_password_invalid)
            } else {
                if (continuation.isActive) continuation.resume(password)
                dialog.dismiss()
            }
        }
    }
}

/** Writes only a new empty SAF output and verifies its bytes after the provider closes it. */
internal suspend fun publishBackupDocument(
    resolver: android.content.ContentResolver,
    uri: Uri,
    source: File,
    canceled: () -> Boolean = { false },
) {
    val digest = source.inputStream().use { stream(it, null, canceled) }
    val alreadyWritten = openBackupSource(resolver, uri).use { it.read() } != -1
    val output = if (alreadyWritten) null else resolver.openOutputStream(uri, "w")
    if (output == null) throw IOException("New output unavailable")
    output.use { destination -> source.inputStream().use { stream(it, destination, canceled) } }
    if (!MessageDigest.isEqual(digest, openBackupSource(resolver, uri).use { stream(it, null, canceled) })) {
        throw IOException("Output verification failed")
    }
}

private fun openBackupSource(resolver: android.content.ContentResolver, uri: Uri): InputStream =
    uri.takeIf { it.scheme == "content" }?.let(resolver::openInputStream) ?: throw IOException("Document unavailable")

private suspend fun stream(input: InputStream, output: OutputStream?, canceled: () -> Boolean): ByteArray {
    val digest = MessageDigest.getInstance("SHA-256")
    val buffer = ByteArray(64 * 1024)
    var bytes = 0L
    while (true) {
        currentCoroutineContext().ensureActive()
        if (canceled()) throw IOException("Backup cancellation requested")
        val count = input.read(buffer)
        if (count < 0) break
        bytes += count
        if (count == 0 || bytes > BACKUP_BYTES) throw IOException("Invalid backup stream length")
        output?.write(buffer, 0, count)
        digest.update(buffer, 0, count)
    }
    return digest.digest()
}

@Composable
internal fun BackupControls(files: BackupFiles, enabled: Boolean) {
    var encrypted by remember { mutableStateOf(false) }
    var preferences by remember { mutableStateOf(false) }
    var incomplete by remember { mutableStateOf(false) }
    var restorePreferences by remember { mutableStateOf(false) }
    val canChoose = enabled && !files.busy
    Column {
        Text(stringResource(R.string.backup_title))
        Row(verticalAlignment = Alignment.CenterVertically) {
            Checkbox(encrypted, { encrypted = it }, enabled = canChoose)
            Text(stringResource(R.string.backup_encrypt))
        }
        Row(verticalAlignment = Alignment.CenterVertically) {
            Checkbox(preferences, { preferences = it }, enabled = canChoose)
            Text(stringResource(R.string.backup_preferences))
        }
        if (!encrypted) Text(stringResource(R.string.backup_plain_contents))
        Row(verticalAlignment = Alignment.CenterVertically) {
            Checkbox(incomplete, { incomplete = it }, enabled = canChoose)
            Text(stringResource(R.string.backup_incomplete))
        }
        TextButton(onClick = { files.chooseExport(encrypted, preferences, incomplete) }, enabled = canChoose) {
            Text(stringResource(R.string.backup_create))
        }
        TextButton(
            onClick = { files.chooseInput(false) },
            enabled = canChoose
        ) { Text(stringResource(R.string.backup_verify)) }
        Row(verticalAlignment = Alignment.CenterVertically) {
            Checkbox(restorePreferences, { restorePreferences = it }, enabled = canChoose)
            Text(stringResource(R.string.backup_restore_preferences))
        }
        TextButton(onClick = { files.chooseInput(true, restorePreferences) }, enabled = canChoose) {
            Text(stringResource(R.string.backup_restore))
        }
        if (files.cancellable) {
            TextButton(onClick = files::cancel) { Text(stringResource(R.string.cancel)) }
        }
        TextButton(
            onClick = files::chooseDataset,
            enabled = canChoose
        ) { Text(stringResource(R.string.backup_switch_dataset)) }
    }
}
