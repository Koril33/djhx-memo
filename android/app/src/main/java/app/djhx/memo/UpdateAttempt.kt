package app.djhx.memo

import android.content.Context
import android.content.SharedPreferences
import org.json.JSONObject

internal fun JSONObject.updateIdentity(): UpdateIdentity {
    val platform = getJSONObject("android")
    return UpdateIdentity(
        platform.getString("application_id"),
        getString("version"),
        platform.getLong("version_code"),
        getString("sha256")
    )
}

/** Written in the same commit as the session ID or temporary URI, before the system can take over. */
internal fun SharedPreferences.Editor.recordAttempt(
    attempt: String,
    mode: String,
    target: UpdateIdentity
): SharedPreferences.Editor = putString("attempt", attempt)
    .putString("mode", mode)
    .putString("package", target.applicationId)
    .putString("version", target.version)
    .putLong("code", target.versionCode)
    .putString("sha256", target.sha256)

internal fun SharedPreferences.Editor.clearAttempt(): SharedPreferences.Editor =
    remove("attempt").remove("mode").remove("package").remove("version").remove("code").remove("sha256")

/** Missing legacy metadata never establishes a successful install. */
@Suppress("DEPRECATION") // Integer package info flags support API 29.
internal fun SharedPreferences.installedResult(context: Context): InstallationResult {
    val attempt = getString("attempt", null) ?: return InstallationResult.UNKNOWN
    val bound = when (getString("mode", null)) {
        "session" -> getInt("session", -1) >= 0
        "external" -> getString("external_attempt", null) == attempt && getLong("external_code", 0) == getLong("code", -1)
        else -> false
    }
    if (!bound) return InstallationResult.UNKNOWN
    val actual = context.packageManager.getPackageInfo(context.packageName, 0)
    // PackageManager may already report replacement while the callback still runs in the old process.
    if (actual.longVersionCode != BuildConfig.VERSION_CODE.toLong() || actual.versionName != BuildConfig.VERSION_NAME) {
        return InstallationResult.UNKNOWN
    }
    return UpdateIdentity(
        getString("package", null).orEmpty(),
        getString("version", null).orEmpty(),
        getLong("code", 0),
        getString("sha256", null).orEmpty()
    ).resultFor(actual.packageName, actual.versionName, actual.longVersionCode)
}
