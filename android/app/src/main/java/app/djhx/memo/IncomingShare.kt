package app.djhx.memo

import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.net.Uri
import android.os.CancellationSignal
import android.os.Process
import android.os.SystemClock
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import java.io.File
import java.io.InputStream
import java.util.UUID
import java.util.concurrent.atomic.AtomicReference
import kotlin.coroutines.coroutineContext

/** Immutable preview. These private files are the only input to the later consented transaction. */
internal class IncomingShare(val caption: String, val images: List<File>, val thumbnails: List<Bitmap>) {
    val id: String = UUID.randomUUID().toString()
    fun dispose() = images.forEach { it.delete() }
}

/** Activity recreations retain only this in-memory request, never the text or source URI in a Bundle. */
internal class ShareInbox(private val app: Context, private val scope: CoroutineScope) {
    var ready by mutableStateOf<IncomingShare?>(null)
        private set
    var loading by mutableStateOf(false)
        private set
    var additional by mutableStateOf(false)
        private set
    var submitting by mutableStateOf(false)
    var error by mutableStateOf<Int?>(null)
    private var job: Job? = null
    private var next: Intent? = null
    private val folder = File(app.cacheDir, "share-in")

    private val cleanup = scope.launch(
        Dispatchers.IO
    ) { folder.listFiles()?.filter { it.isFile }?.forEach { it.delete() } }

    fun receive(intent: Intent) {
        if (ready != null || loading || submitting) {
            if (next == null) next = intent
            additional = true
            return
        }
        error = null
        loading = true
        val staged = mutableListOf<File>()
        job = scope.launch {
            try {
                cleanup.join()
                val item = withTimeoutOrNull(30_000) {
                    withContext(Dispatchers.IO) { readShare(app, intent, folder, staged) }
                } ?: throw IllegalArgumentException("Share expired")
                ready = item
                loading = false
                delay(10 * 60_000)
                if (!submitting && ready === item) {
                    ready = null
                    item.dispose()
                    error = R.string.incoming_expired
                }
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (_: Exception) {
                error = R.string.incoming_failed
                loading = false
            } finally {
                if (!submitting) staged.forEach { it.delete() }
            }
        }
    }

    fun chooseNext(replace: Boolean) {
        val pending = next
        next = null
        additional = false
        if (replace && pending != null && !submitting) {
            discard()
            receive(pending)
        }
    }

    suspend fun commit(
        model: MemoModel,
        gateway: CoreBridge,
        item: IncomingShare,
        target: IncomingTarget,
        selection: ImageSelectionSource,
    ): org.json.JSONObject? {
        submitting = true
        return try {
            val safe = model.acceptsIncoming() && !model.composingText && model.document == target.document
            if (!safe || !model.flush()) {
                error = R.string.incoming_stale
                return null
            }
            val current = gateway.obj("state")
            val revision = current.optJSONObject("attachments")?.nullableString("selection_revision")
            val stale = current.optJSONObject("profile")?.optString("id") != target.profile ||
                revision != target.selectionRevision || model.document != target.document
            val valid = model.acceptsIncoming() && !model.updateLocked && model.currentTarget(target, selection)
            if (stale || !valid) {
                error = R.string.incoming_stale
                return null
            }
            gateway.insertShare(item, target, revision).also { discard() }
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (failure: CoreFailure) {
            discard()
            error = errorResource(failure.code)
            null
        } catch (_: Exception) {
            // A failed bridge may have committed. Do not replay the write on a later Intent.
            discard()
            error = R.string.incoming_unconfirmed
            null
        } finally {
            submitting = false
        }
    }

    private fun MemoModel.currentTarget(target: IncomingTarget, source: ImageSelectionSource): Boolean {
        if (target.mode != IncomingMode.CURSOR) return true
        return content == target.before && source.selection(content) == target.selection &&
            selected?.optString("id") == target.id && selected?.optString("generation") == target.generation
    }

    fun discard() {
        job?.cancel()
        ready?.dispose()
        ready = null
        error = null
        loading = false
    }
}

private suspend fun readShare(
    context: Context,
    intent: Intent,
    folder: File,
    staged: MutableList<File>
): IncomingShare {
    val (caption, uris) = incomingParts(intent)
    require(uris.isNotEmpty() || caption.isNotBlank())
    require(uris.isEmpty() || folder.isDirectory || folder.mkdir())
    val thumbnails = uris.map { uri ->
        coroutineContext.ensureActive()
        requireReadGrant(context, uri)
        val file = File.createTempFile("incoming-", ".tmp", folder)
        staged.add(file)
        require(folder.usableSpace > MAX_IMAGE_INPUT_BYTES)
        copyIncomingImage(context, uri, file)
        thumbnail(file)
    }
    return IncomingShare(caption, staged, thumbnails)
}

private fun requireReadGrant(context: Context, uri: Uri) {
    require(uri.scheme == "content" && uri.userInfo == null)
    val authority = requireNotNull(uri.authority)
    require('@' !in authority && authority.isNotBlank())
    val provider = requireNotNull(context.packageManager.resolveContentProvider(authority, 0))
    require(provider.applicationInfo.uid != Process.myUid())
    val permission = context.checkUriPermission(
        uri,
        Process.myPid(),
        Process.myUid(),
        Intent.FLAG_GRANT_READ_URI_PERMISSION
    )
    require(permission == PackageManager.PERMISSION_GRANTED)
}

/**
 * Never wait for an uncooperative provider on cancellation. Signals unblock the provider open,
 * closing the stream interrupts a pipe read. A late result cannot reach the confirmation sheet.
 */
private suspend fun copyIncomingImage(context: Context, uri: Uri, file: File): Unit =
    suspendCancellableCoroutine { continuation ->
        val signal = CancellationSignal()
        val stream = AtomicReference<InputStream?>()
        continuation.invokeOnCancellation {
            Dispatchers.IO.dispatch(continuation.context) {
                runCatching { signal.cancel() }
                runCatching { stream.get()?.close() }
            }
        }
        Dispatchers.IO.dispatch(continuation.context) {
            val result = runCatching {
                val resolver = context.contentResolver
                requireNotNull(resolver.openAssetFileDescriptor(uri, "r", signal)).use { descriptor ->
                    require(descriptor.length <= MAX_IMAGE_INPUT_BYTES)
                    descriptor.createInputStream().use { input ->
                        stream.set(input)
                        writeIncomingImage(input, file) { continuation.context.ensureActive() }
                    }
                }
            }
            stream.set(null)
            if (continuation.isActive) continuation.resumeWith(result) else file.delete()
        }
    }

private fun writeIncomingImage(input: InputStream, file: File, checkActive: () -> Unit) {
    val start = SystemClock.elapsedRealtime()
    checkActive()
    file.outputStream().use { output ->
        var size = 0L
        val buffer = ByteArray(64 * 1024)
        while (true) {
            checkActive()
            val count = input.read(buffer)
            if (count < 0) break
            size += count
            require(count > 0 && size <= MAX_IMAGE_INPUT_BYTES && SystemClock.elapsedRealtime() - start <= 30_000)
            output.write(buffer, 0, count)
        }
    }
}

private fun thumbnail(file: File): Bitmap {
    val options = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeFile(file.path, options)
    require(options.outMimeType == "image/jpeg" || options.outMimeType == "image/png")
    require(options.outWidth in 1..16384 && options.outHeight in 1..16384)
    require(options.outWidth.toLong() * options.outHeight <= 16_000_000L)
    options.inJustDecodeBounds = false
    while (maxOf(options.outHeight, options.outWidth) / options.inSampleSize.coerceAtLeast(1) > 192) {
        options.inSampleSize = options.inSampleSize.coerceAtLeast(1) * 2
    }
    return requireNotNull(BitmapFactory.decodeFile(file.path, options))
}

/** EXTRA_STREAM and ClipData can mirror each other. Preserve repeated occurrences within a source. */
internal fun incomingParts(intent: Intent): Pair<String, List<Uri>> {
    val multiple = intent.action == Intent.ACTION_SEND_MULTIPLE
    require(multiple || intent.action == Intent.ACTION_SEND)
    require(intent.data == null && intent.selector == null)
    checkSharePermissionFlags(intent)
    val clip = intent.clipData
    require((clip?.itemCount ?: 0) <= MAX_PICKED_IMAGES)
    val messages = mutableListOf<String>()
    fun readText(value: CharSequence?) {
        if (value != null) {
            require(value.length <= 1024 * 1024)
            messages.add(value.toString().replace("\r\n", "\n").replace('\r', '\n'))
        }
    }

    @Suppress("DEPRECATION")
    val explicit = intent.extras?.get(Intent.EXTRA_TEXT)
    when (explicit) {
        null -> Unit
        is CharSequence -> readText(explicit)
        is List<*> -> {
            require(multiple && explicit.size <= MAX_PICKED_IMAGES)
            explicit.forEach { readText(it as CharSequence?) }
        }
        else -> throw IllegalArgumentException("Invalid caption")
    }
    val clipped = buildList {
        if (clip != null) {
            for (i in 0 until clip.itemCount) {
                val item = clip.getItemAt(i)
                require(item.intent == null)
                readText(item.text)
                item.uri?.let { add(it) }
            }
        }
    }

    @Suppress("DEPRECATION")
    val streams = if (!intent.hasExtra(Intent.EXTRA_STREAM)) {
        emptyList()
    } else if (multiple) {
        requireNotNull(intent.getParcelableArrayListExtra<Uri>(Intent.EXTRA_STREAM)).toList()
    } else {
        listOf(requireNotNull(intent.getParcelableExtra<Uri>(Intent.EXTRA_STREAM)))
    }
    require(clipped.isEmpty() || streams.isEmpty() || clipped == streams)
    val uris = streams.ifEmpty { clipped }
    checkShareType(intent, uris, multiple)
    if (explicit is List<*>) require(explicit.size == uris.size)
    val caption = messages.firstOrNull().orEmpty()
    require(messages.all { it == caption } && caption.toByteArray().size <= 1024 * 1024)
    return caption to uris
}

private fun checkSharePermissionFlags(intent: Intent) {
    val unsafe = Intent.FLAG_GRANT_WRITE_URI_PERMISSION or Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION or
        Intent.FLAG_GRANT_PREFIX_URI_PERMISSION
    require(intent.flags and unsafe == 0)
}

private fun checkShareType(intent: Intent, uris: List<Uri>, multiple: Boolean) {
    if (uris.isEmpty()) {
        require(!multiple && intent.type == "text/plain")
    } else {
        require(intent.flags and Intent.FLAG_GRANT_READ_URI_PERMISSION != 0)
        require(intent.type in setOf("image/*", "image/jpeg", "image/png"))
        require(uris.size in 1..MAX_PICKED_IMAGES && (multiple || uris.size == 1))
    }
}
