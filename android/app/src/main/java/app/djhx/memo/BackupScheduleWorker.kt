package app.djhx.memo

import android.annotation.SuppressLint
import android.content.Context
import android.net.Uri
import androidx.annotation.MainThread
import androidx.work.Constraints
import androidx.work.CoroutineWorker
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.PeriodicWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.WorkerParameters
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.isActive
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import uniffi.djhx_memo_core.BackupCancellation
import uniffi.djhx_memo_core.BackupException
import uniffi.djhx_memo_core.NativeBackupSchedule
import uniffi.djhx_memo_core.ScheduledAuthority
import uniffi.djhx_memo_core.privateBackupStaging
import java.io.File
import java.io.IOException
import java.util.UUID
import java.util.concurrent.TimeUnit

private const val SCHEDULED_WORK = "memo-backup-schedule"
internal const val MAX_SCHEDULED_BYTES = 64L * 1024 * 1024 * 1024 + 17L * 1024 * 1024

internal data class ScheduleSettings(
    val interval: Int,
    val retained: Int,
    val capacityBytes: Long?,
    val passphrase: String?,
)

internal data class ScheduleView(
    val context: String,
    val dataset: String,
    val job: JSONObject?,
    val status: Int = 0,
)

private data class TaskAuthority(val directory: JSONObject, val secretRef: String?)

internal class BackupScheduler(private val app: MemoApplication) {
    private val grants = app.getSharedPreferences("backup_task_authority", Context.MODE_PRIVATE)
    private val credentials = KeystoreCredentials.backupSecrets(app)

    private var editor: Pair<MainActivity, suspend () -> Boolean>? = null

    @MainThread
    fun connectEditor(owner: MainActivity, flush: suspend () -> Boolean) {
        editor = owner to flush
    }

    @MainThread
    fun disconnectEditor(owner: MainActivity) {
        if (editor?.first === owner) editor = null
    }

    private suspend fun flushEditor(): Boolean = withContext(Dispatchers.Main.immediate) {
        editor?.second?.invoke() ?: true
    }

    private fun native(): NativeBackupSchedule = NativeBackupSchedule(app.storagePaths, app.packageName)

    private fun authorizationKey(context: String, dataset: String, task: String): String =
        listOf(context, dataset, task).joinToString(":")

    private fun authorityFor(key: String): TaskAuthority? =
        grants.getString(key, null)?.let { saved ->
            runCatching {
                val value = JSONObject(saved)
                TaskAuthority(value.getJSONObject("directory"), value.nullableString("secret_ref"))
            }.getOrNull()
        }

    private fun statusKey(task: String): String = "status:" + task

    private fun statusRes(status: String?): Int = when (status) {
        "retention" -> R.string.backup_schedule_retention_pending
        "target" -> R.string.storage_grant_unavailable
        "secret" -> R.string.backup_schedule_secret_unavailable
        "recovery" -> R.string.backup_schedule_recovery
        "failed" -> R.string.backup_failed
        else -> 0
    }

    private fun jobFor(jobs: String, dataset: String): JSONObject? =
        JSONArray(jobs).objects().firstOrNull { it.getString("dataset_id") == dataset }

    fun view(): ScheduleView = native().use { schedule ->
        val (context, dataset) = schedule.selection()
        val job = jobFor(schedule.jobs(), dataset)
        val status = job?.let { statusRes(grants.getString(statusKey(it.getString("task_id")), null)) } ?: 0
        ScheduleView(context, dataset, job, status)
    }

    fun ensureWorker() {
        val work = PeriodicWorkRequestBuilder<BackupScheduleWorker>(1, TimeUnit.HOURS)
            .setConstraints(Constraints.Builder().setRequiresStorageNotLow(true).build())
            .build()
        WorkManager.getInstance(app).enqueueUniquePeriodicWork(SCHEDULED_WORK, ExistingPeriodicWorkPolicy.KEEP, work)
    }

    fun refreshWorker() {
        native().use { schedule ->
            if (JSONArray(schedule.jobs()).objects().any { it.optBoolean("enabled") }) {
                ensureWorker()
            } else {
                WorkManager.getInstance(app).cancelUniqueWork(SCHEDULED_WORK)
            }
        }
    }

    @SuppressLint("ApplySharedPref")
    fun configure(view: ScheduleView, directory: Uri, options: ScheduleSettings) = native().use { schedule ->
        val (context, dataset) = schedule.selection()
        if (context != view.context || dataset != view.dataset || !verifyPersistentBackupTarget(app, directory)) {
            throw IOException("Target or selection changed")
        }
        val existing = jobFor(schedule.jobs(), dataset)
        if (existing?.getString("task_id") != view.job?.getString("task_id")) {
            throw IOException("Schedule changed")
        }
        val task = existing?.getString("task_id") ?: UUID.randomUUID().toString()
        val key = authorizationKey(context, dataset, task)
        val target = scheduledSafLocation(app, directory)
        val secretRef = storeSecret(key, options.passphrase)
        val previous = grants.getString(key, null)
        val authority = JSONObject().put("directory", target).put("secret_ref", secretRef ?: JSONObject.NULL)
        if (!grants.edit().putString(key, authority.toString()).commit()) throw IOException("Authorization storage")
        try {
            schedule.save(jobJson(task, dataset, target, options, secretRef).toString(), target.toString(), secretRef)
        } catch (error: BackupException) {
            grants.edit().putString(key, previous).commit()
            throw error
        }
        grants.edit().remove(statusKey(task)).apply()
        ensureWorker()
    }

    private fun storeSecret(key: String, passphrase: String?): String? {
        if (passphrase == null) return null
        val reference = key + ":" + UUID.randomUUID()
        if (!credentials.save(reference, passphrase)) throw IOException("Backup secret storage")
        return reference
    }

    fun disable(view: ScheduleView) {
        val task = view.job?.getString("task_id") ?: return
        native().use { schedule ->
            val (context, dataset) = schedule.selection()
            if (context != view.context || dataset != view.dataset) throw IOException("Schedule changed")
            schedule.delete(task)
        }
        refreshWorker()
    }

    suspend fun runDue() {
        if (app.updates.installing || !app.updateExclusion.enterStorage()) throw ScheduledBackupBusy()
        try {
            executeDue()
        } finally {
            app.updateExclusion.leaveStorage()
        }
    }

    private suspend fun executeDue() = native().use { schedule ->
        val pending = schedule.pendingOutput()?.let(::JSONObject)?.getJSONObject("output")?.getString("task_id")
        val job = if (pending == null) {
            JSONArray(schedule.due()).objects().firstOrNull()
        } else {
            JSONArray(schedule.jobs()).objects().firstOrNull { it.getString("task_id") == pending }
        }
        if (job == null) return@use
        val storedStatus = grants.getString(statusKey(job.getString("task_id")), null)
        // Preserve the exact pending receipt for recovery. Without a receipt,
        // auth and retention failures require an explicit new settings decision.
        if (pending == null && storedStatus in setOf("target", "secret", "recovery", "retention")) return@use
        if (!flushEditor()) throw ScheduledBackupBusy()
        executeJob(schedule, job)
    }

    private suspend fun executeJob(schedule: NativeBackupSchedule, job: JSONObject) {
        val task = job.getString("task_id")
        val (context, dataset) = schedule.selection()
        val key = authorizationKey(context, dataset, task)
        val grant = authorityFor(key)
        val uri = grant?.directory?.nullableString("uri")?.let(Uri::parse)
        if (grant == null || uri == null || !verifyPersistentBackupTarget(app, uri)) {
            grants.edit().putString(statusKey(task), "target").apply()
            return
        }
        val secret = grant.secretRef?.takeIf { it.startsWith(key + ":") }?.let(credentials::load)
        if (grant.secretRef != null && secret == null) {
            grants.edit().putString(statusKey(task), "secret").apply()
            return
        }
        try {
            val candidates = publish(schedule, job, task, uri, grant, secret)
            val status = if (JSONArray(candidates).length() > 0) "retention" else null
            grants.edit().putString(statusKey(task), status).apply()
        } catch (error: BackupException) {
            val status = when (error) {
                is BackupException.Unknown, is BackupException.Corrupt -> "recovery"
                is BackupException.Permission, is BackupException.Ownership -> "target"
                is BackupException.Secret -> "secret"
                is BackupException.Busy -> throw ScheduledBackupBusy()
                else -> "failed"
            }
            grants.edit().putString(statusKey(task), status).apply()
        }
    }

    private suspend fun publish(
        schedule: NativeBackupSchedule,
        job: JSONObject,
        task: String,
        uri: Uri,
        grant: TaskAuthority,
        secret: String?,
    ): String {
        val staging = File(app.cacheDir, "scheduled-backup")
        privateBackupStaging(staging.absolutePath)
        val bound = job.nullableString("capacity_bytes")?.toLongOrNull()?.coerceAtMost(MAX_SCHEDULED_BYTES)
            ?: MAX_SCHEDULED_BYTES
        val coroutine = currentCoroutineContext()
        coroutine.ensureActive()
        return BackupCancellation().use { cancellation ->
            val authority = ScheduledAuthority(
                task,
                grant.directory.toString(),
                grant.secretRef,
                secret,
                staging.absolutePath,
                bound.toULong(),
            )
            SafScheduledBackupTarget(app, uri, staging) {
                if (!coroutine.isActive) cancellation.request()
                coroutine.isActive && !cancellation.requested()
            }.use { target ->
                val retention = app.gateway.runScheduledBackup(schedule, authority, target, cancellation)
                coroutine.ensureActive()
                retention
            }
        }
    }
}

private fun jobJson(
    task: String,
    dataset: String,
    target: JSONObject,
    options: ScheduleSettings,
    secretRef: String?,
): JSONObject = JSONObject()
    .put("task_id", task)
    .put("dataset_id", dataset)
    .put("enabled", true)
    .put("target", target)
    .put("scope", JSONObject().put("kind", "dataset_all").put("dataset_id", dataset))
    .put("interval_hours", options.interval)
    .put("retain_successful", options.retained)
    .put("capacity_bytes", options.capacityBytes?.toString() ?: JSONObject.NULL)
    .put("encryption", if (secretRef == null) "none" else "age_passphrase")
    .put("secret_ref", secretRef ?: JSONObject.NULL)
    .put("last_success_at", JSONObject.NULL)
    .put("next_due_at", JSONObject.NULL)

internal class ScheduledBackupBusy : Exception()

/** WorkManager checks eligible jobs while the native coordinator owns snapshots and receipts. */
class BackupScheduleWorker(context: Context, parameters: WorkerParameters) : CoroutineWorker(context, parameters) {
    override suspend fun doWork(): Result = withContext(Dispatchers.IO) {
        try {
            (applicationContext as MemoApplication).backupScheduler.runDue()
            Result.success()
        } catch (error: CancellationException) {
            throw error
        } catch (_: ScheduledBackupBusy) {
            Result.retry()
        } catch (_: BackupException.Busy) {
            Result.retry()
        } catch (_: BackupException) {
            Result.failure()
        } catch (_: IOException) {
            Result.failure()
        }
    }
}
