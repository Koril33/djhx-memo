package app.djhx.memo

import android.content.ClipData
import android.content.ContentProvider
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.database.Cursor
import android.database.MatrixCursor
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.os.ParcelFileDescriptor
import android.os.SystemClock
import android.provider.OpenableColumns
import java.io.File
import java.io.FileNotFoundException
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap

/** Individual read-only capabilities. URI segments never become filesystem paths. */
internal object NoteCopies {
    private const val LIFETIME = 10 * 60 * 1000L
    private val leases = ConcurrentHashMap<Uri, Lease>()
    private val handler = Handler(Looper.getMainLooper())
    private const val folderName = "outgoing-notes"
    data class Lease(val file: File, val mime: String, val owner: Any, val until: Long)

    fun reset(context: Context) {
        File(context.cacheDir, folderName).deleteRecursively()
    }

    fun folder(context: Context) = File(File(context.cacheDir, folderName), UUID.randomUUID().toString())
        .apply { check(mkdirs()) }

    private fun revoke(context: Context, uri: Uri) {
        val old = leases.remove(uri) ?: return
        context.revokeUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION)
        old.file.delete()
        old.file.parentFile?.delete()
    }

    fun invalidate(context: Context) {
        leases.forEach { (uri, lease) -> if (lease.owner !== ImageClip.epoch) revoke(context, uri) }
    }

    fun lookup(uri: Uri): Lease? = leases[uri]?.takeIf {
        it.owner === ImageClip.epoch && SystemClock.elapsedRealtime() < it.until
    }

    fun send(context: Context, files: List<File>, mime: String) {
        check(files.isNotEmpty() && files.size <= 24)
        val app = context.applicationContext
        val uris = ArrayList<Uri>()
        files.forEach { file ->
            val uri = Uri.Builder().scheme("content").authority(context.packageName + ".outgoing-notes")
                .appendPath(UUID.randomUUID().toString()).appendPath(file.name).build()
            leases[uri] = Lease(file, mime, ImageClip.epoch, SystemClock.elapsedRealtime() + LIFETIME)
            handler.postDelayed({ revoke(app, uri) }, LIFETIME)
            uris += uri
        }
        val intent = Intent(if (uris.size == 1) Intent.ACTION_SEND else Intent.ACTION_SEND_MULTIPLE).apply {
            type = mime
            if (uris.size == 1) {
                putExtra(Intent.EXTRA_STREAM, uris.first())
            } else {
                putParcelableArrayListExtra(Intent.EXTRA_STREAM, uris)
            }
            clipData = ClipData.newRawUri("Note", uris.first()).also { clip ->
                uris.drop(1).forEach { clip.addItem(ClipData.Item(it)) }
            }
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        }
        var handed = false
        try {
            context.startActivity(Intent.createChooser(intent, null))
            handed = true
        } finally {
            if (!handed) uris.forEach { revoke(app, it) }
        }
    }
}

class NoteCopyProvider : ContentProvider() {
    override fun onCreate() = true
    override fun getType(uri: Uri) = NoteCopies.lookup(uri)?.mime
    override fun openFile(uri: Uri, mode: String): ParcelFileDescriptor {
        if (mode != "r") throw FileNotFoundException()
        val file = NoteCopies.lookup(uri)?.file ?: throw FileNotFoundException()
        return ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY)
    }
    override fun query(
        uri: Uri,
        projection: Array<out String>?,
        selection: String?,
        selectionArgs: Array<out String>?,
        sortOrder: String?
    ): Cursor? {
        val file = NoteCopies.lookup(uri)?.file ?: return null
        val names = arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE)
        val keys = projection?.filter { it in names }?.toTypedArray() ?: names
        return MatrixCursor(keys).apply {
            addRow(keys.map { if (it == OpenableColumns.DISPLAY_NAME) file.name else file.length() })
        }
    }
    override fun insert(uri: Uri, values: ContentValues?): Uri = throw UnsupportedOperationException()
    override fun delete(uri: Uri, selection: String?, selectionArgs: Array<out String>?): Int =
        throw UnsupportedOperationException()
    override fun update(uri: Uri, values: ContentValues?, selection: String?, selectionArgs: Array<out String>?): Int =
        throw UnsupportedOperationException()
}
