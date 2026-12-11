package app.djhx.memo

import android.app.Activity
import android.app.AlertDialog
import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.activity.result.contract.ActivityResultContracts
import androidx.lifecycle.lifecycleScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.djhx_memo_core.NativeStorageOverview
import uniffi.djhx_memo_core.nativeStorageOverview
import uniffi.djhx_memo_core.storageManifest
import java.io.IOException

/** The settings inventory and export preview share one native snapshot. */
internal class StorageInventory(private val activity: MainActivity) {
    private var pendingReport: String? = null
    private val exporter =
        activity.registerForActivityResult(ActivityResultContracts.CreateDocument("application/json"), ::export)
    private val directory =
        activity.registerForActivityResult(ActivityResultContracts.StartActivityForResult()) { result ->
            if (result.resultCode == Activity.RESULT_OK) result.data?.let(::authorize)
        }

    fun show() {
        activity.lifecycleScope.launch {
            val (survey, grants) = withContext(Dispatchers.IO) {
                val context = activity.applicationContext
                val overview = nativeStorageOverview(nativeStoragePaths(context), context.packageName)
                overview to persistentBackupTargets(context)
            }
            val message = summary(activity, survey, grants)
            AlertDialog.Builder(activity)
                .setTitle(R.string.storage_overview)
                .setMessage(message)
                .setPositiveButton(R.string.storage_manifest) { _, _ -> confirmExport(survey) }
                .setNeutralButton(R.string.storage_grants) { _, _ -> manageGrants(grants) }
                .setNegativeButton(android.R.string.cancel, null)
                .show()
        }
    }

    private fun confirmExport(survey: NativeStorageOverview) {
        val paths = survey.categories.mapNotNull { it.path }
        val prompt = listOf(activity.getString(R.string.storage_manifest_paths)) + paths
        AlertDialog.Builder(activity)
            .setTitle(R.string.storage_manifest)
            .setMessage(prompt.joinToString("\n"))
            .setPositiveButton(R.string.storage_manifest_redacted) { _, _ -> launchExport(survey, false) }
            .setNeutralButton(R.string.storage_manifest_include_paths) { _, _ -> launchExport(survey, true) }
            .setNegativeButton(android.R.string.cancel, null)
            .show()
    }

    private fun launchExport(survey: NativeStorageOverview, includePaths: Boolean) {
        if (pendingReport != null) return
        val started = runCatching {
            pendingReport = storageManifest(survey, includePaths)
            exporter.launch("djhx-memo-storage.json")
        }.isSuccess
        if (!started) {
            pendingReport = null
            report(R.string.storage_file_failed)
        }
    }

    private fun export(uri: Uri?) {
        val document = pendingReport
        pendingReport = null
        if (uri == null || document == null) return
        activity.lifecycleScope.launch {
            val saved = withContext(Dispatchers.IO) {
                runCatching {
                    writeNewStorageDocument(activity.contentResolver, uri, document.toByteArray(Charsets.UTF_8))
                }.isSuccess
            }
            report(if (saved) R.string.storage_manifest_exported else R.string.storage_file_failed)
        }
    }

    private fun manageGrants(grants: List<Uri>) {
        AlertDialog.Builder(activity)
            .setTitle(R.string.storage_grants)
            .setItems(grants.map(Uri::toString).toTypedArray()) { _, index -> confirmRevocation(grants[index]) }
            .setPositiveButton(R.string.storage_grant_choose) { _, _ ->
                if (runCatching { directory.launch(backupDirectoryPickerIntent()) }.isFailure) {
                    report(R.string.storage_file_failed)
                }
            }
            .setNegativeButton(android.R.string.cancel, null)
            .show()
    }

    private fun confirmRevocation(uri: Uri) {
        AlertDialog.Builder(activity)
            .setTitle(R.string.storage_grant_revoke)
            .setMessage(uri.toString())
            .setPositiveButton(R.string.storage_grant_revoke) { _, _ ->
                activity.lifecycleScope.launch {
                    val revoked = withContext(Dispatchers.IO) {
                        runCatching { revokeBackupTarget(activity, uri) }.isSuccess
                    }
                    if (revoked) show() else report(R.string.storage_file_failed)
                }
            }
            .setNegativeButton(android.R.string.cancel, null)
            .show()
    }

    private fun authorize(picked: Intent) {
        activity.lifecycleScope.launch {
            try {
                withContext(Dispatchers.IO) { authorizeBackupTarget(activity, picked) }
                show()
            } catch (_: IOException) {
                report(R.string.storage_grant_unavailable)
            } catch (_: SecurityException) {
                report(R.string.storage_grant_unavailable)
            }
        }
    }

    private fun report(message: Int) {
        AlertDialog.Builder(activity).setMessage(message)
            .setPositiveButton(android.R.string.ok, null).show()
    }
}

private val storageCategories = mapOf(
    "data" to R.string.storage_category_data,
    "config" to R.string.storage_category_config,
    "state" to R.string.storage_category_state,
    "cache" to R.string.storage_category_cache,
    "bootstrap" to R.string.storage_category_bootstrap,
    "updates" to R.string.storage_category_updates,
    "framework" to R.string.storage_category_framework,
    "credentials" to R.string.storage_category_credentials,
    "backup_target" to R.string.storage_grants,
)

private fun summary(
    context: Context,
    survey: NativeStorageOverview,
    grants: List<Uri>,
): String = buildList {
    add(context.getString(R.string.storage_android_private))
    if (!survey.registered) add(context.getString(R.string.storage_file_failed))
    for (item in survey.categories) {
        val scope = when (item.backupScope) {
            "notes" -> R.string.storage_scope_notes
            "preferences_optional" -> R.string.storage_scope_preferences
            else -> R.string.storage_scope_excluded
        }
        val size = item.bytes?.let { android.text.format.Formatter.formatFileSize(context, it.toLong()) }
            ?: context.getString(R.string.storage_size_unavailable)
        add(context.getString(storageCategories.getValue(item.category)))
        item.path?.let(::add)
        add(context.getString(scope) + " · " + size)
    }
    if (grants.isEmpty()) {
        add(context.getString(R.string.storage_grant_unset))
    } else {
        addAll(grants.map(Uri::toString))
    }
}.joinToString("\n")
