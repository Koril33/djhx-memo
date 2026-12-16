package app.djhx.memo

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import android.net.Uri
import android.provider.Settings
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.net.toUri
import androidx.lifecycle.Lifecycle
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject
import uniffi.djhx_memo_core.CoreException
import uniffi.djhx_memo_core.UpdateService
import java.io.File
import java.lang.ref.WeakReference

/** Per-device updates; Rust owns catalog trust and bounded downloads. */
@Suppress("TooGenericExceptionCaught") // UI boundary only exposes fixed error codes.
class AppUpdates internal constructor(
    private val app: MemoApplication,
    private val compatibility: UpdateCompatibility,
    private val recovery: InstallRecovery? = null
) {
    constructor(app: MemoApplication) : this(app, UpdateCompatibility(app))
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val nativeService = lazy {
        UpdateService(
            app.storagePaths,
            if (app.packageName == "site.djhx.memo") "android-universal-apk" else "system-managed",
            BuildConfig.VERSION_NAME.substringBefore('-'),
            BuildConfig.VERSION_CODE.toULong(),
            app.packageName
        )
    }
    private val service by nativeService
    internal fun importPreferences(bytes: ByteArray) = service.importPreferences(bytes)
    private val journal = app.getSharedPreferences("updates-install", Context.MODE_PRIVATE)
    private var confirmationIntent: Intent? = null
    private var activity = WeakReference<MainActivity>(null)
    var status by mutableStateOf(JSONObject())
        private set
    var installing by mutableStateOf(journal.getInt("session", -1) >= 0 || compatibility.pending)
        private set
    var installError by mutableStateOf(
        journal.getString("last_failure", null)?.takeIf { it in persistentInstallErrors }
    )
        private set
    var needsConfirmation by mutableStateOf(false)
        private set
    var preferencesPending by mutableStateOf(false)
        private set
    private var pendingCommands by mutableIntStateOf(0)
    val operationPending: Boolean get() = pendingCommands > 0
    private val order = UpdateSnapshotOrder()
    private val scheduler = ForegroundUpdates(
        app,
        scope,
        { service },
        { installing || recoveryRequired || operationPending || preferencesPending },
        { operationPending },
        ::publish,
        { ticket -> perform("automatic", ticket) }
    )
    private var verification: Pair<UpdateIdentity, Long>? = null
    private var preparedVersion: String? = null
    private var verificationId = 0L
    internal var ready by mutableStateOf<UpdateIdentity?>(null)
        private set
    internal var platformFailure by mutableStateOf<String?>(null)
        private set
    internal var foreground by mutableStateOf(false)
        private set
    private var submissionActive = false
    private var finishing by mutableStateOf(false)
    private var resumePending by mutableStateOf(false)
    var recoveryRequired by mutableStateOf(compatibility.needsCleanup)
        private set

    /** Cleanup alone never blocks editing once core and the foreground state are restored. */
    internal val coreLocked: Boolean get() = installing || resumePending

    internal val systemInstallerCallbacks: Set<String> get() = compatibility.callbacks
    val waitingForSystemInstaller: Boolean get() = installing && compatibility.pending

    /** A journaled session remains cancelable even if its confirmation callback was lost. */
    val canCancelInstallation: Boolean get() = !submissionActive && !finishing &&
        (recoveryRequired || installing && (journal.getInt("session", -1) >= 0 || compatibility.pending))

    /** A replaced Activity cannot invalidate the new foreground session. */
    fun foreground(screen: MainActivity?, active: Boolean) {
        if (!active && screen !== activity.get()) return
        // A replacement Activity may start before the old one stops. Never reuse a pending
        // APK check whose completion is tied to the previous foreground ticket.
        ready = null
        verification = null
        activity = WeakReference(if (active) screen else null)
        foreground = active && screen != null
        if (active) reconcileInstallation()
        if (screen != null) scheduler.foreground(foreground)
    }

    /** Verify process identity first, even when the installer already discarded its session. */
    internal fun reconcileInstallation() {
        if (!installing || submissionActive || finishing) return
        if (resolveInstalled()) return
        if (compatibility.pending) return
        val id = journal.getInt("session", -1)
        val session = app.packageManager.packageInstaller.getSessionInfo(id)
        if (session == null) {
            showInstallError("UPDATE_INSTALL_UNKNOWN")
        } else if (!session.isCommitted) {
            runCatching { app.packageManager.packageInstaller.abandonSession(id) }
            finish(false)
        }
    }

    private fun resolveInstalled(): Boolean {
        return when (journal.installedResult(app)) {
            InstallationResult.MATCH -> {
                finish(true)
                true
            }
            InstallationResult.SUPERSEDED -> {
                finish(false, superseded = true)
                true
            }
            InstallationResult.UNKNOWN -> false
        }
    }

    /** Snapshot reads never schedule an HTTP operation. */
    suspend fun refresh() {
        publish(updateState { service.snapshot() })
    }

    internal suspend fun preferencesImported() {
        refresh()
        scheduler.wake()
    }

    private suspend fun publish(state: JSONObject) {
        if (!order.accept(state.optString("instance_id"), state.optLong("revision"))) {
            if (state.optString("error") != "UPDATE_STORAGE" || state.has("instance_id")) return
        }
        status = state
        val approved = state.optJSONObject("candidate")?.takeIf {
            state.optString("phase") == "ready" && state.optBoolean("package_verified") &&
                state.optBoolean("catalog_verified") && state.optBoolean("operation_finished") &&
                state.optLong("catalog_expires_at") > System.currentTimeMillis() / 1000L
        }?.updateIdentity()
        // Reuse success, failure and ongoing APK parsing for the same native package operation.
        // Network/progress-only snapshots can arrive faster than PackageManager returns.
        val key = approved?.let { it to state.optLong("operation_id") }
        if (key != null && verification == key) return
        verification = null
        ready = null
        platformFailure = null
        val id = ++verificationId
        if (approved == null || !foreground) return
        verification = key
        val ticket = scheduler.generation
        val error = withContext(Dispatchers.IO) {
            try {
                val packageFile = File(state.getString("cache_location"), "package.bin")
                UpdateInstaller(app).verify(packageFile, state.getJSONObject("candidate"))
                null
            } catch (failure: UpdateFailure) {
                failure.code
            } catch (_: Exception) {
                "UPDATE_PACKAGE"
            }
        }
        if (id != verificationId || !scheduler.current(ticket)) return
        if (state.optLong("catalog_expires_at") <= System.currentTimeMillis() / 1000L) return
        platformFailure = error
        if (error == null) ready = approved
    }

    private suspend fun updateState(read: () -> String): JSONObject = withContext(Dispatchers.IO) {
        try {
            JSONObject(read())
        } catch (_: CoreException) {
            JSONObject().put("phase", "failed").put("error", "UPDATE_STORAGE")
        }
    }

    /** Sends a fixed UI intent; paths, signing keys and URLs never come from this interface. */
    fun action(name: String) { scope.launch { perform(name) } }

    private suspend fun perform(name: String) = perform(name, scheduler.generation)

    private suspend fun perform(name: String, ticket: Long) {
        if (!scheduler.current(ticket)) return
        if (installing || recoveryRequired || preferencesPending) return
        if (operationPending && name != "cancel" && name != "check") return
        if (name == "check" || name == "download") showInstallError(null)
        pendingCommands++
        if (name == "check" || name == "download") scheduler.wake()
        try {
            if (name != "cancel" && name != "automatic") scheduler.sample()
            if (!scheduler.current(ticket)) return
            val result = updateState {
                if (!scheduler.current(ticket)) return@updateState service.snapshot()
                when (name) {
                    "check" -> service.check(true)
                    "automatic" -> service.automaticStep()
                    "download" -> service.download(true, false)
                    "defer" -> service.defer()
                    "cancel" -> {
                        service.cancel()
                        service.snapshot()
                    }
                    else -> service.snapshot()
                }
            }
            if (scheduler.current(ticket)) publish(result)
        } finally {
            pendingCommands--
            if (name != "automatic") scheduler.wake()
        }
    }

    /** Serializes preference edits so rapid controls cannot overwrite each other's fields. */
    fun preferences(autoCheck: Boolean, policy: String) {
        if (preferencesPending || installing || recoveryRequired) return
        preferencesPending = true
        scope.launch {
            try {
                publish(updateState { service.preferences(autoCheck, policy) })
            } finally {
                preferencesPending = false
                scheduler.wake()
            }
        }
    }

    /** A source edit cancels the old transfer and waits for Rust's operation gate. */
    fun changeSource(source: String, customBaseUrl: String? = null) {
        if (source !in setOf("memo", "github", "custom")) return
        if (source == "custom" && customBaseUrl == null) return
        if (preferencesPending || installing || recoveryRequired) return
        preferencesPending = true
        scope.launch {
            try {
                val result = updateState {
                    if (customBaseUrl == null) {
                        service.setDownloadSource(source)
                    } else {
                        service.setCustomDownloadBase(customBaseUrl)
                    }
                }
                publish(result)
            } finally {
                preferencesPending = false
                scheduler.wake()
            }
        }
    }

    /** Saves an APK through the caller's new SAF document without starting installation. */
    internal suspend fun saveVerifiedPackage(uri: Uri) {
        if (uri.scheme != "content") updateFailure("UPDATE_STORAGE")
        if (installing || recoveryRequired || operationPending) {
            updateFailure("UPDATE_BUSY")
        }
        val release = status.optJSONObject("candidate") ?: updateFailure("UPDATE_PACKAGE")
        pendingCommands++
        try {
            withContext(Dispatchers.IO) {
                val directory = File(app.cacheDir, "update-export")
                uniffi.djhx_memo_core.privateBackupStaging(directory.absolutePath)
                val temporary = File(directory, "${java.util.UUID.randomUUID()}.apk")
                try {
                    val code = service.saveVerifiedPackage(temporary.absolutePath)
                    if (code != "OK") updateFailure(code)
                    UpdateInstaller(app).verify(temporary, release)
                    publishBackupDocument(app.contentResolver, uri, temporary)
                } finally {
                    temporary.delete()
                }
            }
        } finally {
            pendingCommands--
            scheduler.wake()
        }
    }

    /** Browser recovery is separate from the trusted in-app installation path. */
    fun openReleasePage() {
        try {
            val intent = Intent(
                Intent.ACTION_VIEW,
                "https://github.com/Koril33/djhx-memo/releases/latest".toUri()
            ).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            app.startActivity(intent)
        } catch (_: ActivityNotFoundException) { showInstallError("UPDATE_BROWSER") }
    }

    /** Revalidates the candidate, asks for source permission, and saves before a native handoff. */
    fun install(model: MemoModel) = startInstall(model, false, ready)

    private fun acceptInstallation(): Boolean {
        val screen = activity.get() ?: return false
        if (!app.packageManager.canRequestPackageInstalls()) {
            try {
                screen.startActivity(
                    Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, "package:${app.packageName}".toUri())
                )
            } catch (_: ActivityNotFoundException) { showInstallError("UPDATE_INSTALL_UNAVAILABLE") }
            return false
        }
        if (!app.updateExclusion.beginInstallation()) {
            showInstallError("UPDATE_BUSY")
            return false
        }
        return true
    }

    /** Both routes must retain the exact candidate bound to the visible action. */
    internal fun startInstall(model: MemoModel, systemInstaller: Boolean, approved: UpdateIdentity?) {
        if (installing || recoveryRequired) return
        if (operationPending || preferencesPending) return
        if (approved == null || approved != ready || !acceptInstallation()) return
        val ticket = scheduler.generation
        scope.launch {
            installing = true
            submissionActive = true
            showInstallError(null)
            var staged: StagedUpdate? = null
            try {
                if (recoveryRequired) updateFailure("UPDATE_INSTALL_RECOVERY")
                if (!model.flushForScheduledBackup()) updateFailure("UPDATE_SAVE")
                val data = prepareCandidate(approved)
                val file = File(data.getString("path"))
                val release = data.getJSONObject("release")
                staged = if (systemInstaller) withContext(Dispatchers.IO) { compatibility.stage(file, release) } else null
                if (!scheduler.current(ticket)) updateFailure("UPDATE_INSTALL_BACKGROUND")
                if (!model.prepareUpdate()) updateFailure("UPDATE_SAVE")
                val external = staged
                if (external != null) {
                    withContext(Dispatchers.IO) {
                        requireHandoff(ticket, approved)
                        compatibility.begin(external, release)
                        requireHandoff(ticket, approved)
                    }
                    // Resolve after the journal write: rotation/backgrounding may replace the Activity.
                    if (!scheduler.current(ticket)) updateFailure("UPDATE_INSTALL_BACKGROUND")
                    val active = activity.get() ?: updateFailure("UPDATE_INSTALL_BACKGROUND")
                    active.launchUpdateInstaller(external)
                } else {
                    withContext(Dispatchers.IO) {
                        UpdateInstaller(app).submit(file, release) { requireHandoff(ticket, approved) }
                    }
                }
            } catch (error: kotlinx.coroutines.CancellationException) {
                finish(false)
                throw error
            } catch (error: Exception) {
                showInstallError(
                    when (error) {
                        is UpdateFailure -> error.code
                        is SecurityException -> "UPDATE_INSTALL_BLOCKED"
                        is ActivityNotFoundException -> "UPDATE_INSTALL_UNAVAILABLE"
                        else -> "UPDATE_INSTALL"
                    }
                )
                finish(false)
            } finally {
                submissionActive = false
                staged?.takeIf { compatibility.attempt != it.attempt }?.let(::discardUnused)
            }
            refresh()
        }
    }

    private suspend fun prepareCandidate(approved: UpdateIdentity): JSONObject {
        val prepared = withContext(Dispatchers.IO) {
            JSONObject(service.prepareInstallFor(approved.version, approved.sha256))
        }
        if (!prepared.optBoolean("ok")) updateFailure(prepared.optString("error", "UPDATE_INSTALL"))
        preparedVersion = approved.version
        val data = prepared.getJSONObject("data")
        val release = data.getJSONObject("release")
        if (release.updateIdentity() != approved) updateFailure("UPDATE_PACKAGE")
        withContext(Dispatchers.IO) { UpdateInstaller(app).verify(File(data.getString("path")), release) }
        return data
    }

    private fun requireHandoff(ticket: Long, approved: UpdateIdentity) {
        val state = JSONObject(service.snapshot())
        if (state.optLong("catalog_expires_at") <= System.currentTimeMillis() / 1000L) updateFailure("UPDATE_EXPIRED")
        if (state.optString("phase") != "preparing" || !state.optBoolean("catalog_verified") ||
            state.optJSONObject("candidate")?.updateIdentity() != approved
        ) {
            updateFailure("UPDATE_CHANGED")
        }
        if (!scheduler.current(ticket)) updateFailure("UPDATE_INSTALL_BACKGROUND")
    }

    private fun discardUnused(staged: StagedUpdate) {
        if (!compatibility.discard(staged)) {
            recoveryRequired = true
            try {
                compatibility.deferCleanup(staged)
            } catch (_: Exception) { /* Keep the visible recovery state. */ }
            showInstallError("UPDATE_INSTALL_RECOVERY")
        }
    }

    /** Handles only the installation session recorded by this application. */
    @Suppress("DEPRECATION") // API 29 has no typed Parcelable overload.
    fun receive(intent: Intent) {
        if (intent.getIntExtra(PackageInstaller.EXTRA_SESSION_ID, -2) != journal.getInt("session", -1)) return
        val attempt = journal.getString("attempt", null)
        if (attempt != null && intent.action != "${app.packageName}.UPDATE_STATUS.$attempt") return
        if (finishing || resolveInstalled()) return
        installing = true
        val result = intent.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE)
        if (result == PackageInstaller.STATUS_PENDING_USER_ACTION) {
            val confirmation = intent.getParcelableExtra<Intent>(Intent.EXTRA_INTENT)
            if (confirmation == null) {
                showInstallError("UPDATE_INSTALL")
                finish(false)
                return
            }
            confirmationIntent = Intent(confirmation)
            if (!journal.edit().remove("continuation").putBoolean("confirmation_pending", true).commit()) {
                showInstallError("UPDATE_INSTALL_RECOVERY")
                return
            }
            needsConfirmation = true
            continueInstallation()
        } else if (result == PackageInstaller.STATUS_SUCCESS) {
            // The old process cannot confirm the new code. Retain the attempt for startup reconciliation.
            confirmationIntent = null
            needsConfirmation = false
            showInstallError("UPDATE_INSTALL_UNKNOWN")
        } else {
            showInstallError(installFailureCode(result))
            finish(false)
        }
    }

    /** Reopens a system-supplied confirmation only when the Activity is available. */
    fun continueInstallation() {
        val screen = activity.get() ?: return
        if (screen.isDestroyed || screen.isFinishing || !screen.lifecycle.currentState.isAtLeast(Lifecycle.State.STARTED)) return
        try {
            val pending = confirmationIntent?.let(::Intent) ?: return
            screen.startActivity(pending)
        } catch (_: Exception) {
            showInstallError("UPDATE_INSTALL")
        }
    }

    /** Ends local waiting; only an owned PackageInstaller session can actually be abandoned. */
    fun cancelInstallation() {
        if (!canCancelInstallation || resolveInstalled()) return
        val id = journal.getInt("session", -1)
        if (id >= 0) runCatching { app.packageManager.packageInstaller.abandonSession(id) }
        showInstallError(if (compatibility.pending) "UPDATE_INSTALL_WAIT_CANCELED" else "UPDATE_INSTALL_CANCELED")
        finish(false)
    }

    /** Activity results alone are not success: the OS-installed package must reach the target. */
    fun systemInstallerReturned(attempt: String) {
        if (!compatibility.pending || compatibility.attempt != attempt || finishing) return
        try {
            compatibility.acknowledge(attempt)
            if (!resolveInstalled()) showInstallError("UPDATE_INSTALL_UNKNOWN")
        } catch (_: Exception) { showInstallError("UPDATE_INSTALL_UNKNOWN") }
    }

    private fun showInstallError(code: String?) {
        installError = code
        try {
            val edit = journal.edit()
            if (code in persistentInstallErrors) edit.putString("last_failure", code) else edit.remove("last_failure")
            if (!edit.commit()) {
                recoveryRequired = true
                installError = "UPDATE_INSTALL_RECOVERY"
            }
        } catch (_: Exception) {
            recoveryRequired = true
            installError = "UPDATE_INSTALL_RECOVERY"
        }
    }

    private suspend fun settleAttempt(version: String?, success: Boolean) {
        if (recovery != null) {
            if (!success) recovery.markFailed()
            return
        }
        withContext(Dispatchers.IO) {
            if (version != null) {
                val receipt = JSONObject(service.finishInstallation(version, success))
                val refused = receipt.optString("outcome") !in setOf("completed", "merged")
                val blocked = refused || receipt.optString("error") == "UPDATE_STORAGE"
                if (blocked) updateFailure("UPDATE_INSTALL_RECOVERY")
            } else if (!success) {
                service.installationFailed()
            }
        }
    }

    private fun finish(success: Boolean, expectedAttempt: String? = compatibility.attempt, superseded: Boolean = false) {
        if (finishing || expectedAttempt != compatibility.attempt) return
        val version = journal.getString("version", null) ?: preparedVersion
        finishing = true
        if (success || superseded) showInstallError(null)
        confirmationIntent = null
        needsConfirmation = false
        scope.launch {
            // Preserve the binding across a crash until the core has consumed its attempt.
            val cleaned = try {
                settleAttempt(version, success)
                preparedVersion = null
                withContext(Dispatchers.IO) {
                    val discarded = compatibility.clear(expectedAttempt)
                    val reset = journal.edit().clearAttempt()
                        .remove("session").remove("continuation").remove("confirmation_pending")
                    discarded && reset.commit()
                }
            } catch (_: Exception) {
                false
            }
            if (!cleaned) {
                recoveryRequired = true
                showInstallError("UPDATE_INSTALL_RECOVERY")
            }
            try {
                if (recovery != null) recovery.resume() else app.gateway.resumeAfterUpdate()
                // onStart may have been blocked while the restored installation journal locked UI.
                var active: Boolean
                do {
                    active = activity.get() != null
                    app.gateway.call("foreground", "active" to active)
                } while (active != (activity.get() != null))
                // An explicit retry starts with installing=false. Keep the previous
                // failure visible until both asynchronous recovery steps have returned.
                resumePending = false
                recoveryRequired = !cleaned
            } catch (_: Exception) {
                resumePending = true
                recoveryRequired = true
                showInstallError("UPDATE_SAVE")
            } finally {
                // A new attempt must not race a delayed release from this installation.
                app.updateExclusion.finishInstallation()
                finishing = false
                installing = false
                refresh()
                scheduler.wake()
            }
        }
    }
}

/** Separates the recoverable native bookkeeping and core-resume boundaries. */
internal interface InstallRecovery {
    suspend fun markFailed()
    suspend fun resume()
}
