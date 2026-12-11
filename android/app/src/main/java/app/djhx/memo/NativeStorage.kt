package app.djhx.memo

import android.content.Context
import uniffi.djhx_memo_core.StoragePaths
import uniffi.djhx_memo_core.prepareStorage

/** Shared by the Activity, background coordinator and updater for this installed package. */
internal fun openNativeStorage(context: Context): StoragePaths {
    val app = context.applicationContext
    val paths = StoragePaths(
        data = app.filesDir.resolve("data").absolutePath,
        config = app.filesDir.resolve("config").absolutePath,
        state = app.noBackupFilesDir.resolve("state").absolutePath,
        cache = app.cacheDir.absolutePath,
    )
    prepareStorage(paths, app.packageName)
    return paths
}
