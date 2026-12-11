package app.djhx.memo

import android.content.ContentResolver
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.DocumentsContract
import android.provider.DocumentsContract.Document
import java.io.IOException
import java.io.InputStream
import java.security.SecureRandom
import java.util.UUID

private const val BACKUP_GRANT = Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION

/** System picker for scheduled backup trees. It grants only the user-selected subtree. */
internal fun backupDirectoryPickerIntent(): Intent =
    Intent(Intent.ACTION_OPEN_DOCUMENT_TREE).addFlags(
        BACKUP_GRANT or Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION or Intent.FLAG_GRANT_PREFIX_URI_PERMISSION,
    )

/** Existing read/write tree grants are capabilities of the provider, not ordinary file paths. */
internal fun persistentBackupTargets(context: Context): List<Uri> =
    context.contentResolver.persistedUriPermissions
        .filter { it.isReadPermission && it.isWritePermission && DocumentsContract.isTreeUri(it.uri) }
        .map { it.uri }

/** Revalidate authorization and current creation support before each scheduled execution. */
internal fun verifyPersistentBackupTarget(context: Context, uri: Uri): Boolean =
    runCatching {
        uri in persistentBackupTargets(context) &&
            directoryFlags(context.contentResolver, treeDocument(uri)) and Document.FLAG_DIR_SUPPORTS_CREATE != 0
    }.getOrDefault(false)

/** Persist an explicit picker grant and verify create, close, read-back and safe cleanup. */
internal fun authorizeBackupTarget(context: Context, picked: Intent): Uri {
    val uri = pickedTreeUri(picked)
    val directory = treeDocument(uri)
    val resolver = context.contentResolver
    val existingGrant = resolver.persistedUriPermissions.firstOrNull { it.uri == uri }
    var existingFlags = 0
    if (existingGrant?.isReadPermission == true) existingFlags = existingFlags or Intent.FLAG_GRANT_READ_URI_PERMISSION
    if (existingGrant?.isWritePermission == true) existingFlags = existingFlags or Intent.FLAG_GRANT_WRITE_URI_PERMISSION
    val newlyGrantedFlags = BACKUP_GRANT and existingFlags.inv()
    resolver.takePersistableUriPermission(uri, BACKUP_GRANT)
    val verified = runCatching {
        if (!verifyPersistentBackupTarget(context, uri)) throw IOException("Provider cannot create files")
        probeDirectory(resolver, directory)
    }
    val failure = verified.exceptionOrNull()
    if (failure != null && newlyGrantedFlags != 0) {
        // Preserve the original verification error even if Android has already revoked the grant.
        runCatching { resolver.releasePersistableUriPermission(uri, newlyGrantedFlags) }
            .exceptionOrNull()?.let(failure::addSuppressed)
    }
    verified.getOrThrow()
    return uri
}

private fun pickedTreeUri(picked: Intent): Uri {
    if (picked.flags and BACKUP_GRANT != BACKUP_GRANT) throw SecurityException("Missing tree grant")
    return picked.data ?: throw IOException("Directory not selected")
}

/** Release only the specified persisted tree grant; existing backups remain on the provider. */
internal fun revokeBackupTarget(context: Context, uri: Uri) {
    if (uri in persistentBackupTargets(context)) {
        context.contentResolver.releasePersistableUriPermission(uri, BACKUP_GRANT)
    }
}

internal fun treeDocument(uri: Uri): Uri {
    if (uri.scheme != ContentResolver.SCHEME_CONTENT ||
        uri.toString().toByteArray(Charsets.UTF_8).size > 4096 ||
        !DocumentsContract.isTreeUri(uri)
    ) {
        throw IOException("Unsupported provider URI")
    }
    return DocumentsContract.buildDocumentUriUsingTree(uri, DocumentsContract.getTreeDocumentId(uri))
}

private fun directoryFlags(resolver: ContentResolver, directory: Uri): Int =
    resolver.query(directory, arrayOf(Document.COLUMN_MIME_TYPE, Document.COLUMN_FLAGS), null, null, null)
        ?.use { result ->
            if (result.moveToFirst() && result.getString(0) == Document.MIME_TYPE_DIR) result.getInt(1) else 0
        } ?: 0

private fun childFlags(resolver: ContentResolver, child: Uri, expectedName: String): Int =
    resolver.query(child, arrayOf(Document.COLUMN_DISPLAY_NAME, Document.COLUMN_FLAGS), null, null, null)
        ?.use { result ->
            if (result.moveToFirst() && result.getString(0) == expectedName) result.getInt(1) else 0
        } ?: 0

private fun ownsProbe(resolver: ContentResolver, directory: Uri, probe: Uri, name: String): Boolean =
    probe.authority == directory.authority &&
        DocumentsContract.isChildDocument(resolver, directory, probe) &&
        childFlags(resolver, probe, name) and Document.FLAG_SUPPORTS_DELETE != 0

private fun deleteOwnedProbe(resolver: ContentResolver, directory: Uri, probe: Uri, name: String) {
    if (!ownsProbe(resolver, directory, probe, name) || !DocumentsContract.deleteDocument(resolver, probe)) {
        throw IOException("Provider could not remove the probe file")
    }
}

private fun probeDirectory(resolver: ContentResolver, directory: Uri) {
    val name = "djhx-memo-probe-" + UUID.randomUUID() + ".tmp"
    val probe = DocumentsContract.createDocument(resolver, directory, "application/octet-stream", name)
        ?: throw IOException("Provider cannot create documents")
    if (!ownsProbe(resolver, directory, probe, name)) {
        throw IOException("Provider does not support checked deletion")
    }

    val roundTrip = runCatching {
        val data = ByteArray(32).also(SecureRandom()::nextBytes)
        writeNewStorageDocument(resolver, probe, data)
    }
    val cleanup = runCatching { deleteOwnedProbe(resolver, directory, probe, name) }
    roundTrip.exceptionOrNull()?.let { failure ->
        cleanup.exceptionOrNull()?.let(failure::addSuppressed)
    }
    roundTrip.getOrThrow()
    cleanup.getOrThrow()
}

/** A newly created SAF document is accepted only after close and exact bounded read-back. */
internal fun writeNewStorageDocument(resolver: ContentResolver, uri: Uri, data: ByteArray) {
    openStorageDocument(resolver, uri).use {
        if (it.read() != -1) throw IOException("Output is not empty")
    }
    resolver.openOutputStream(uri, "w")?.use { it.write(data) } ?: throw IOException("Output cannot be written")
    openStorageDocument(resolver, uri).use { verifyStorageDocument(it, data) }
}

private fun openStorageDocument(resolver: ContentResolver, uri: Uri): InputStream {
    if (uri.scheme != ContentResolver.SCHEME_CONTENT) throw IOException("Output is not a document")
    return resolver.openInputStream(uri) ?: throw IOException("Output cannot be inspected")
}

private fun verifyStorageDocument(input: InputStream, data: ByteArray) {
    val verified = ByteArray(data.size)
    var offset = 0
    while (offset < verified.size) {
        val count = input.read(verified, offset, verified.size - offset)
        if (count <= 0) throw IOException("Output is incomplete")
        offset += count
    }
    if (input.read() != -1 || !verified.contentEquals(data)) throw IOException("Output did not verify")
}
