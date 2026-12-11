package app.djhx.memo

import android.app.AlertDialog
import android.content.Context
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.lifecycle.lifecycleScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.djhx_memo_core.StoragePaths
import uniffi.djhx_memo_core.inspectStorage
import uniffi.djhx_memo_core.prepareStorage

/** Shared by the Activity, background coordinator and updater for this installed package. */
internal fun openNativeStorage(context: Context): StoragePaths {
    val app = context.applicationContext
    val paths = nativeStoragePaths(app)
    prepareStorage(paths, app.packageName)
    return paths
}

internal fun nativeStoragePaths(app: Context): StoragePaths =
    StoragePaths(
        data = app.filesDir.resolve("data").absolutePath,
        config = app.filesDir.resolve("config").absolutePath,
        state = app.noBackupFilesDir.resolve("state").absolutePath,
        cache = app.cacheDir.absolutePath,
    )

internal val LocalStorageInventory = staticCompositionLocalOf<(() -> Unit)?> { null }

internal val LocalStorageInspection = staticCompositionLocalOf<(() -> Unit)?> { null }

internal fun MainActivity.showStorageInspection() {
    lifecycleScope.launch {
        val report = withContext(Dispatchers.IO) {
            inspectStorage(nativeStoragePaths(applicationContext), packageName, BuildConfig.DEBUG)
        }
        fun flag(value: Boolean): String = getString(if (value) R.string.storage_yes else R.string.storage_no)
        val summary = getString(
            R.string.storage_inspection_summary,
            flag(report.registryValid),
            flag(report.previousRegistryAvailable),
            flag(report.transactionPending),
            report.unavailableSpaces.size,
            report.unregisteredSpaces.size,
        )
        val locations = (report.unavailableSpaces + report.unregisteredSpaces).take(12)
        AlertDialog.Builder(this@showStorageInspection)
            .setTitle(R.string.storage_inspection)
            .setMessage((listOf(summary) + locations).joinToString("\n"))
            .setPositiveButton(android.R.string.ok, null)
            .show()
    }
}
