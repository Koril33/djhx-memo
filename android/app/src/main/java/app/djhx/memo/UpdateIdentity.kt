package app.djhx.memo

/** Exact identity approved by the user. A newer manual install can unblock without confirming this attempt. */
internal data class UpdateIdentity(
    val applicationId: String,
    val version: String,
    val versionCode: Long,
    val sha256: String
) {
    fun resultFor(installedId: String, installedVersion: String?, installedCode: Long): InstallationResult = when {
        applicationId != installedId || versionCode <= 0 || version.isEmpty() ||
            !sha256.matches(Regex("[0-9a-f]{64}")) -> InstallationResult.UNKNOWN
        installedCode > versionCode -> InstallationResult.SUPERSEDED
        installedCode == versionCode && version == installedVersion -> InstallationResult.MATCH
        else -> InstallationResult.UNKNOWN
    }
}

internal enum class InstallationResult { UNKNOWN, MATCH, SUPERSEDED }

/** An older process or a late read cannot override a newer snapshot from this service. */
internal class UpdateSnapshotOrder {
    private var instance: String? = null
    private var revision = -1L

    fun accept(id: String, sequence: Long): Boolean {
        if (id.isEmpty() || sequence < revision) return false
        if (instance != null && id != instance) return false
        instance = id
        revision = sequence
        return true
    }
}

/** Changes on every stop and start, so a late check cannot start a transfer after returning. */
internal class UpdateActivation(private val startupDelay: Long = (3000L..10000L).random()) {
    @Volatile
    var generation = 0L
        private set

    @Volatile
    var visible = false
        private set

    private var firstDeadline: Long? = null

    fun change(active: Boolean) {
        generation++
        visible = active
    }

    fun current(ticket: Long): Boolean = visible && ticket == generation

    fun remaining(now: Long, blocked: Boolean): Long {
        if (visible && !blocked && firstDeadline == null) firstDeadline = now + startupDelay
        return ((firstDeadline ?: now) - now).coerceAtLeast(0)
    }
}
