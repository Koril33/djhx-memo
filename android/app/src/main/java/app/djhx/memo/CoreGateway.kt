package app.djhx.memo

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.ImageDecoder
import android.net.Uri
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import uniffi.djhx_memo_core.CoreException
import uniffi.djhx_memo_core.LocalPreviewNode
import uniffi.djhx_memo_core.LocalPreviewObject
import uniffi.djhx_memo_core.MemoApp

/** 平台后台调用契约；测试可以验证 UI 的并发协调而不重写同步规则。 */
interface CoreBridge {
    suspend fun call(action: String, vararg fields: Pair<String, Any?>): Any
    suspend fun obj(action: String, vararg fields: Pair<String, Any?>): JSONObject = call(action, *fields) as JSONObject
    suspend fun array(action: String, vararg fields: Pair<String, Any?>): JSONArray = call(action, *fields) as JSONArray
}

/** 单进程 core 入口。所有数据库与网络业务都在 Rust 中执行，调用移到 IO 线程。 */
class CoreGateway(context: Context) : CoreBridge {
    /** Native installation barrier after the UI has saved its latest buffer. */
    suspend fun pauseForUpdate() = withContext(Dispatchers.IO) {
        try { core.pauseForUpdate() } catch (_: CoreException) { updateFailure("UPDATE_SAVE") }
    }

    /** Resumes notes and background work after a canceled/failed update. */
    suspend fun resumeAfterUpdate() = withContext(Dispatchers.IO) { core.resumeAfterUpdate() }
    private val appContext = context.applicationContext
    private val coreGuard = Any()
    private var current: MemoApp? = null
    private val core: MemoApp
        get() = synchronized(coreGuard) { current ?: openCore().also { current = it } }

    private fun openCore(): MemoApp {
        val opened = try {
            MemoApp.openNative(
                (appContext as? MemoApplication)?.storagePaths ?: openNativeStorage(appContext),
                appContext.packageName,
                KeystoreCredentials(appContext),
                BuildConfig.DEBUG,
            )
        } catch (_: CoreException) {
            throw CoreFailure("STORAGE_RECOVERY_REQUIRED", "")
        }
        return opened.also { app ->
            // 后台首次初始化不能默认持有 SSE；Activity.onStart 再显式激活前台。
            app.invoke("{\"action\":\"foreground\",\"active\":false}")
        }
    }

    internal suspend fun activateDataset(id: String, revision: String) = withContext(Dispatchers.IO) {
        synchronized(coreGuard) {
            val previous = core
            val paths = (appContext as MemoApplication).storagePaths
            previous.activateSavedDataset(paths, appContext.packageName, revision, id, BuildConfig.DEBUG)
            // The old handle is drained by core, including operations acquired
            // before this swap. Further lookups can only open the committed root.
            current = null
            previous.destroy()
            core.invoke("{\"action\":\"foreground\",\"active\":true}")
        }
    }

    override suspend fun call(action: String, vararg fields: Pair<String, Any?>): Any = withContext(Dispatchers.IO) {
        val request = JSONObject().put("action", action)
        fields.forEach { (key, value) -> request.put(key, value ?: JSONObject.NULL) }
        resultData(core.invoke(request.toString()))
    }

    internal suspend fun writeBackup(
        preferences: uniffi.djhx_memo_core.NativePreferences?,
        staging: java.io.File,
        archive: java.io.File,
        allowIncomplete: Boolean,
        password: String?,
        cancel: uniffi.djhx_memo_core.BackupCancellation,
    ): String = withContext(Dispatchers.IO) {
        core.writeNativeBackup(
            preferences,
            staging.absolutePath,
            archive.absolutePath,
            allowIncomplete,
            password,
            cancel
        )
    }

    internal fun runScheduledBackup(
        schedule: uniffi.djhx_memo_core.NativeBackupSchedule,
        authority: uniffi.djhx_memo_core.ScheduledAuthority,
        target: uniffi.djhx_memo_core.ScheduledBackupTarget,
        cancel: uniffi.djhx_memo_core.BackupCancellation,
    ): String = core.runScheduledBackup(schedule, authority, target, cancel)

    internal suspend fun restoreBackup(
        verified: uniffi.djhx_memo_core.NativeVerifiedBackup,
        target: uniffi.djhx_memo_core.RestoreDestination,
        cancel: uniffi.djhx_memo_core.BackupCancellation,
    ): String = withContext(Dispatchers.IO) { core.restoreNativeBackup(verified, target, cancel) }

    internal suspend fun insertImage(request: JSONObject, image: ImageSource): JSONObject = withContext(
        Dispatchers.IO
    ) {
        try {
            withImageSources(appContext, image) { inputs ->
                resultData(core.insertLocalImages(request.toString(), inputs)) as JSONObject
            }
        } catch (_: SecurityException) {
            throw CoreFailure("ATTACHMENT_READ_FAILED", "")
        } catch (_: java.io.IOException) {
            throw CoreFailure("ATTACHMENT_READ_FAILED", "")
        }
    }

    internal suspend fun previewImages(profileId: String, id: String, generation: String): List<LocalPreviewNode> = withContext(
        Dispatchers.IO
    ) {
        val anchor = obj("attachment_editor_anchor", "profile_id" to profileId)
            .put("profile_id", profileId).put("id", id).put("expected_generation", generation)
        core.localPreviewNodes(anchor.toString())
    }

    internal suspend fun prepareImageExport(request: JSONObject): uniffi.djhx_memo_core.LocalExport = withContext(
        Dispatchers.IO
    ) {
        try {
            if (request.optBoolean("note_set")) {
                core.prepareNoteSetExport(request.toString())
            } else {
                core.prepareLocalNoteExport(request.toString())
            }
        } catch (_: uniffi.djhx_memo_core.LocalExportException) {
            throw CoreFailure("EXPORT_FAILED", "")
        }
    }

    internal suspend fun decodeImage(
        grant: LocalPreviewObject,
        columnWidth: Int = 640,
        maxBytes: Int = 640 * 640 * 4
    ): Bitmap? = withContext(Dispatchers.IO) {
        val image = core.readLocalPreviewObject(grant)
        val size = previewSize(image.width.toInt(), image.height.toInt(), columnWidth, maxBytes)
        // Decode directly to the actual display width. A power-of-two sample based on the
        // longest edge lost most of the text detail in portrait screenshots.
        val source = ImageDecoder.createSource(java.nio.ByteBuffer.wrap(image.bytes))
        val decoded = ImageDecoder.decodeBitmap(source) { decoder, _, _ ->
            decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
            decoder.setTargetColorSpace(android.graphics.ColorSpace.get(android.graphics.ColorSpace.Named.SRGB))
            decoder.setTargetSize(size.width, size.height)
        }
        if (decoded.allocationByteCount <= maxBytes) {
            decoded
        } else {
            decoded.recycle()
            null
        }
    }

    /** One full-resolution bitmap for the actively viewed, bounded Core object only. */
    internal suspend fun loadViewerImage(grant: LocalPreviewObject): ViewerImage = withContext(Dispatchers.IO) {
        val image = core.readLocalPreviewObject(grant)
        val bitmap = checkNotNull(BitmapFactory.decodeByteArray(image.bytes, 0, image.bytes.size))
        check(bitmap.width == image.width.toInt() && bitmap.height == image.height.toInt())
        ViewerImage(bitmap, image.mime, image.bytes.size)
    }

    internal suspend fun copyViewerImage(grant: LocalPreviewObject) {
        val epoch = ImageClip.epoch
        val image = withContext(Dispatchers.IO) { core.readLocalPreviewObject(grant) }
        kotlinx.coroutines.currentCoroutineContext().ensureActive()
        check(epoch === ImageClip.epoch)
        ImageClip.publish(appContext, image.mime, image.bytes)
    }

    internal suspend fun saveViewerImage(grant: LocalPreviewObject, mime: String, destination: Uri) = withContext(
        Dispatchers.IO
    ) {
        require(destination.scheme == "content")
        val epoch = ImageClip.epoch
        // Revalidate the original grant after SAF returns. Never encode the displayed bitmap.
        val image = core.readLocalPreviewObject(grant)
        check(image.mime == mime)
        kotlinx.coroutines.currentCoroutineContext().ensureActive()
        check(epoch === ImageClip.epoch)
        checkNotNull(appContext.contentResolver.openOutputStream(destination, "wt")).use {
            kotlinx.coroutines.currentCoroutineContext().ensureActive()
            check(epoch === ImageClip.epoch)
            it.write(image.bytes)
        }
    }

    private fun resultData(raw: String): Any {
        val result = JSONObject(raw)
        if (!result.optBoolean("ok")) {
            val error = result.optJSONObject("error")
            throw CoreFailure(
                error?.optString("code") ?: "INTERNAL",
                error?.optString("message") ?: "操作失败",
                error?.optBoolean("retryable") == true
            )
        }
        return result.opt("data") ?: JSONObject.NULL
    }
}

/** core 保证消息经过脱敏；平台错误仅使用固定提示，禁止记录正文或凭据。 */
class CoreFailure(val code: String, override val message: String, val retryable: Boolean = false) : Exception(message)

internal fun JSONArray.objects(): List<JSONObject> = (0 until length()).map { getJSONObject(it) }
internal fun JSONObject.nullableString(key: String): String? = if (isNull(
        key
    )
) {
    null
} else {
    optString(key).ifEmpty { null }
}
