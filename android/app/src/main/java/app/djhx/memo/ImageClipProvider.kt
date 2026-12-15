package app.djhx.memo

import android.content.ClipData
import android.content.ClipboardManager
import android.content.ContentProvider
import android.content.ContentValues
import android.content.Context
import android.database.Cursor
import android.database.MatrixCursor
import android.net.Uri
import android.os.Handler
import android.os.HandlerThread
import android.os.Looper
import android.os.ParcelFileDescriptor
import android.os.PersistableBundle
import android.os.ProxyFileDescriptorCallback
import android.os.SystemClock
import android.os.storage.StorageManager
import android.provider.OpenableColumns
import android.system.ErrnoException
import android.system.OsConstants
import java.io.FileNotFoundException
import java.util.UUID

/**
 * One ephemeral, read-only image. Never expose an attachment path or a reusable
 * file root. Closing the viewer leaves the copy usable across app switches.
 * Restart, profile change, clipboard replacement or timeout drops the bytes.
 */
internal object ImageClip {
    private const val TTL = 10 * 60 * 1000L
    private const val CLIP_ID = "app.djhx.memo.imageClip"
    private val main by lazy { Handler(Looper.getMainLooper()) }
    private var listener: ClipboardManager.OnPrimaryClipChangedListener? = null

    internal class Entry(val uri: Uri, val mime: String, val bytes: ByteArray) {
        val expires = SystemClock.elapsedRealtime() + TTL
    }

    @Volatile private var current: Entry? = null
    private var owner: Triple<String?, ShareBinding?, String?>? = null

    @Volatile var epoch = Any()
        private set

    fun bind(space: String?, session: ShareBinding?, selection: String?) {
        val next = Triple(space, session, selection)
        if (owner != next) {
            epoch = Any()
            clear()
            owner = next
        }
    }

    fun resolve(uri: Uri): Entry? = current?.takeIf { it.uri == uri && SystemClock.elapsedRealtime() < it.expires }

    /** Called on the UI thread after core rechecks the exact occurrence. */
    fun publish(context: Context, mime: String, bytes: ByteArray) {
        require(mime == "image/png" || mime == "image/jpeg")
        val clipboard = context.getSystemService(ClipboardManager::class.java)
        val id = UUID.randomUUID().toString()
        val uri = Uri.Builder().scheme(
            "content"
        ).authority(context.packageName + ".clipboard-images").appendPath(id).build()
        val clip = ClipData("Image", arrayOf(mime), ClipData.Item(uri))
        clip.description.extras = PersistableBundle().apply {
            putBoolean("android.content.extra.IS_SENSITIVE", true)
            putString(CLIP_ID, id)
        }
        val previous = current
        val entry = Entry(uri, mime, bytes)
        current = entry
        var submitted = false
        try {
            clipboard.setPrimaryClip(clip)
            // A device policy can silently refuse a clipboard update.
            check(clipboard.primaryClipDescription?.extras?.getString(CLIP_ID) == id)
            submitted = true
        } finally {
            if (!submitted) current = previous
        }
        if (listener == null) {
            val changed = ClipboardManager.OnPrimaryClipChangedListener {
                val active = current ?: return@OnPrimaryClipChangedListener
                val description = try {
                    clipboard.primaryClipDescription
                } catch (_: SecurityException) {
                    null
                }
                if (description?.extras?.getString(CLIP_ID) != active.uri.lastPathSegment) clear()
            }
            clipboard.addPrimaryClipChangedListener(changed)
            listener = changed
        }
        // Capture only the opaque URI, not the image or its source model.
        main.postDelayed({ if (current?.uri == uri) clear() }, TTL)
    }

    fun clear() {
        current = null
    }
}

/** Only the URI explicitly handed to Android's clipboard can resolve. */
class ImageClipProvider : ContentProvider() {
    private val worker by lazy { Handler(HandlerThread("ImageClipReader").apply { start() }.looper) }

    override fun onCreate() = true
    override fun getType(uri: Uri): String? = ImageClip.resolve(uri)?.mime

    override fun query(
        uri: Uri,
        projection: Array<out String>?,
        selection: String?,
        selectionArgs: Array<out String>?,
        sortOrder: String?
    ): Cursor? {
        val image = ImageClip.resolve(uri) ?: return null
        val available = mapOf(
            OpenableColumns.DISPLAY_NAME to if (image.mime == "image/png") "image.png" else "image.jpg",
            OpenableColumns.SIZE to image.bytes.size
        )
        val columns = projection?.filter { it in available } ?: available.keys.toList()
        return MatrixCursor(columns.toTypedArray(), 1).apply { addRow(columns.map { available[it] }) }
    }

    override fun openFile(uri: Uri, mode: String): ParcelFileDescriptor {
        if (mode != "r" || ImageClip.resolve(uri) == null) throw FileNotFoundException()
        val storage = checkNotNull(context).getSystemService(StorageManager::class.java)
        return storage.openProxyFileDescriptor(ParcelFileDescriptor.MODE_READ_ONLY, ImageReader(uri), worker)
    }

    private class ImageReader(val uri: Uri) : ProxyFileDescriptorCallback() {
        private fun bytes() = ImageClip.resolve(uri)?.bytes ?: throw ErrnoException("read", OsConstants.ENOENT)

        override fun onGetSize() = bytes().size.toLong()
        override fun onRead(offset: Long, size: Int, data: ByteArray): Int {
            val bytes = bytes()
            if (offset !in 0L until bytes.size.toLong()) return 0
            val start = offset.toInt()
            val count = minOf(bytes.size - start, size, data.size)
            bytes.copyInto(data, 0, start, start + count)
            return count
        }

        override fun onRelease() = Unit
    }

    override fun insert(uri: Uri, values: ContentValues?): Uri = throw UnsupportedOperationException()
    override fun delete(
        uri: Uri,
        selection: String?,
        selectionArgs: Array<out String>?
    ) = throw UnsupportedOperationException()
    override fun update(uri: Uri, values: ContentValues?, selection: String?, selectionArgs: Array<out String>?) =
        throw UnsupportedOperationException()
}
