package app.djhx.memo

import android.content.Context
import android.content.pm.PackageManager
import android.net.Uri
import android.provider.DocumentsContract
import android.provider.DocumentsContract.Document
import org.json.JSONObject
import uniffi.djhx_memo_core.AttachmentInput
import uniffi.djhx_memo_core.ScheduledBackupTarget
import uniffi.djhx_memo_core.ScheduledDocument
import java.io.File
import java.io.IOException
import java.io.InputStream

internal fun scheduledSafLocation(context: Context, directory: Uri): JSONObject {
    val document = treeDocument(directory)
    val name = context.contentResolver.query(document, arrayOf(Document.COLUMN_DISPLAY_NAME), null, null, null)
        ?.use { cursor -> if (cursor.moveToFirst()) cursor.getString(0) else null }
        ?.filterNot(Char::isISOControl)?.take(100)?.trim()?.takeUnless(String::isEmpty)
        ?: throw IOException("Provider name unavailable")
    return safLocation(directory, name)
}

private fun safLocation(uri: Uri, name: String): JSONObject =
    JSONObject().put("kind", "saf").put("uri", uri.toString()).put("display_name", name)

internal class SafScheduledBackupTarget(
    private val context: Context,
    private val tree: Uri,
    private val staging: File,
    private val active: () -> Boolean,
) : ScheduledBackupTarget, AutoCloseable {
    private val resolver = context.contentResolver
    private val directory = treeDocument(tree)
    private var readback: InputStream? = null

    override fun reserve(backupId: String, encrypted: Boolean): ScheduledDocument? = runCatching {
        if (!active() || !verifyPersistentBackupTarget(context, tree)) return null
        if (providerFingerprint(context, directory, DocumentsContract.getDocumentId(directory)) == null) return null
        val suffix = if (encrypted) ".zip.age" else ".zip"
        val name = "djhx-memo-" + backupId + suffix
        val mime = if (encrypted) "application/octet-stream" else "application/zip"
        val created = DocumentsContract.createDocument(resolver, directory, mime, name) ?: return null
        if (created.authority != tree.authority) return null
        val id = DocumentsContract.getDocumentId(created)
        val uri = DocumentsContract.buildDocumentUriUsingTree(tree, id)
        val identity = authorizedIdentity(uri, name) ?: return null
        if (resolver.openInputStream(uri)?.use { it.read() } != -1) return null
        ScheduledDocument(safLocation(uri, name).toString(), identity)
    }.getOrNull()

    override fun publish(output: ScheduledDocument, privatePath: String): Boolean = runCatching {
        val uri = authorizedOutput(output) ?: return false
        val source = File(privatePath).canonicalFile
        if (!source.isFile || !source.toPath().startsWith(staging.canonicalFile.toPath())) return false
        if (resolver.openInputStream(uri)?.use { it.read() } != -1) return false
        val destination = resolver.openOutputStream(uri, "w") ?: return false
        destination.use { writer ->
            source.inputStream().use sourceRead@{ reader ->
                val buffer = ByteArray(64 * 1024)
                var bytes = 0L
                while (active()) {
                    val length = reader.read(buffer)
                    if (length == -1) return@sourceRead
                    if (length <= 0) throw IOException("Source stalled")
                    bytes += length
                    if (bytes > MAX_SCHEDULED_BYTES) throw IOException("Output limit")
                    writer.write(buffer, 0, length)
                }
                throw IOException("Scheduled operation canceled")
            }
        }
        return authorizedOutput(output) == uri
    }.getOrDefault(false)

    override fun reopen(output: ScheduledDocument): AttachmentInput? = runCatching {
        val uri = authorizedOutput(output) ?: return null
        readback?.close()
        val reader = resolver.openInputStream(uri) ?: return null
        readback = reader
        object : AttachmentInput {
            override fun readChunk(maximum: UInt): ByteArray? {
                if (!active() || maximum == 0u) return null
                return runCatching {
                    val buffer = ByteArray(maximum.coerceAtMost(64u * 1024u).toInt())
                    val count = reader.read(buffer)
                    if (count < 0) byteArrayOf() else if (count == 0) null else buffer.copyOf(count)
                }.getOrNull()
            }
        }
    }.getOrNull()

    private fun authorizedOutput(output: ScheduledDocument): Uri? {
        val location = JSONObject(output.locationJson)
        if (location.optString("kind") != "saf") return null
        val uri = Uri.parse(location.getString("uri"))
        val name = location.getString("display_name")
        return uri.takeIf { authorizedIdentity(it, name) == output.providerIdentity }
    }

    private fun authorizedIdentity(uri: Uri, name: String): String? {
        if (!active() || !verifyPersistentBackupTarget(context, tree)) return null
        if (uri.scheme != "content" || uri.authority != tree.authority ||
            DocumentsContract.getTreeDocumentId(uri) != DocumentsContract.getTreeDocumentId(tree)
        ) {
            return null
        }
        if (!DocumentsContract.isChildDocument(resolver, directory, uri)) return null
        val id = DocumentsContract.getDocumentId(uri)
        val observed = resolver.query(
            uri,
            arrayOf(Document.COLUMN_DISPLAY_NAME, Document.COLUMN_DOCUMENT_ID, Document.COLUMN_MIME_TYPE),
            null, null, null,
        )?.use { cursor ->
            cursor.moveToFirst() && cursor.getString(0) == name && cursor.getString(1) == id &&
                cursor.getString(2) != Document.MIME_TYPE_DIR
        } == true
        if (!observed) return null
        return providerFingerprint(context, uri, id)
    }

    override fun close() {
        runCatching { readback?.close() }
        readback = null
    }
}

@Suppress("DEPRECATION")
private fun providerFingerprint(context: Context, uri: Uri, id: String): String? {
    val authority = uri.authority ?: return null
    val manager = context.packageManager
    val provider = manager.resolveContentProvider(authority, 0) ?: return null
    val cert = manager.getPackageInfo(provider.packageName, PackageManager.GET_SIGNING_CERTIFICATES)
        .signingInfo?.apkContentsSigners?.map { signature -> sha256(signature.toByteArray()) }
        ?.sorted()?.joinToString(",")?.takeUnless(String::isEmpty) ?: return null
    val identity = listOf(authority, provider.packageName, cert, id).joinToString("\u0000")
    return sha256(identity.toByteArray(Charsets.UTF_8))
}
