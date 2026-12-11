package app.djhx.memo

import android.app.Activity
import android.app.AlertDialog
import android.content.ActivityNotFoundException
import android.content.Intent
import android.net.Uri
import android.text.InputFilter
import android.text.InputType
import android.widget.CheckBox
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.ScrollView
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.lifecycle.lifecycleScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.djhx_memo_core.BackupException
import java.io.IOException

internal val LocalBackupSchedule = staticCompositionLocalOf<BackupScheduleSettings?> { null }
private const val MIB = 1024L * 1024

/** Native settings own the picker and the transient password fields used to start future jobs. */
internal class BackupScheduleSettings(
    private val activity: MainActivity,
    private val showMessage: (Int) -> Unit,
) {
    private val scheduler get() = (activity.application as MemoApplication).backupScheduler
    private var choosing: ScheduleView? = null
    private val picker =
        activity.registerForActivityResult(ActivityResultContracts.StartActivityForResult()) { result ->
            val view = choosing
            choosing = null
            if (result.resultCode == Activity.RESULT_OK && view != null) {
                result.data?.let { receive(view, it) }
            }
        }

    fun show() = perform {
        val view = withContext(Dispatchers.IO) { scheduler.view() }
        val dialog = AlertDialog.Builder(activity)
            .setTitle(R.string.backup_schedule_title)
            .setMessage(summary(view))
            .setPositiveButton(R.string.backup_schedule_configure) { _, _ -> choose(view) }
            .setNegativeButton(android.R.string.cancel, null)
        if (view.job != null) {
            dialog.setNeutralButton(R.string.backup_schedule_disable) { _, _ ->
                perform {
                    withContext(Dispatchers.IO) { scheduler.disable(view) }
                    showMessage(R.string.backup_schedule_disabled)
                }
            }
        }
        dialog.show()
    }

    private fun summary(view: ScheduleView): String {
        val job = view.job ?: return activity.getString(R.string.backup_schedule_disabled)
        val target = job.getJSONObject("target").getString("uri")
        val rows = listOf(
            activity.getString(R.string.backup_schedule_best_effort),
            target,
            activity.getString(R.string.backup_schedule_due, job.nullableString("next_due_at") ?: "—"),
            activity.getString(R.string.backup_schedule_success, job.nullableString("last_success_at") ?: "—"),
        )
        val status = if (view.status != 0) listOf(activity.getString(view.status)) else emptyList()
        return (rows + status).joinToString("\n")
    }

    private fun choose(view: ScheduleView) {
        if (choosing != null) return
        choosing = view
        try {
            picker.launch(backupDirectoryPickerIntent())
        } catch (_: ActivityNotFoundException) {
            choosing = null
            showMessage(R.string.storage_grant_unavailable)
        } catch (_: SecurityException) {
            choosing = null
            showMessage(R.string.storage_grant_unavailable)
        }
    }

    private fun receive(view: ScheduleView, picked: Intent) = perform {
        val uri = withContext(Dispatchers.IO) { authorizeBackupTarget(activity, picked) }
        edit(view, uri)
    }

    private fun edit(view: ScheduleView, directory: Uri) {
        val fields = LinearLayout(activity).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(32, 8, 32, 8)
        }
        val interval = field(fields, R.string.backup_schedule_interval, InputType.TYPE_CLASS_NUMBER, 3)
        interval.setText((view.job?.optInt("interval_hours") ?: 24).toString())
        val retained = field(fields, R.string.backup_schedule_retained, InputType.TYPE_CLASS_NUMBER, 3)
        retained.setText((view.job?.optInt("retain_successful") ?: 7).toString())
        val capacity = field(fields, R.string.backup_schedule_capacity, InputType.TYPE_CLASS_NUMBER, 12)
        view.job?.nullableString("capacity_bytes")?.toLongOrNull()?.let { capacity.setText((it / MIB).toString()) }
        val encrypted = CheckBox(activity).apply {
            setText(R.string.backup_encrypt)
            isChecked = view.job?.optString("encryption") == "age_passphrase"
            fields.addView(this)
        }
        val mode = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_PASSWORD
        val password = field(fields, R.string.backup_password, mode, 1025)
        val repeat = field(fields, R.string.backup_repeat_password, mode, 1025)
        fun showPassword() {
            password.visibility = if (encrypted.isChecked) android.view.View.VISIBLE else android.view.View.GONE
            repeat.visibility = password.visibility
        }
        encrypted.setOnCheckedChangeListener { _, _ -> showPassword() }
        showPassword()
        val container = ScrollView(activity).apply { addView(fields) }
        val dialog = AlertDialog.Builder(activity)
            .setTitle(R.string.backup_schedule_configure)
            .setMessage(directory.toString())
            .setView(container)
            .setPositiveButton(android.R.string.ok, null)
            .setNegativeButton(android.R.string.cancel, null)
            .create()
        dialog.setOnDismissListener {
            password.text.clear()
            repeat.text.clear()
        }
        dialog.show()
        dialog.getButton(AlertDialog.BUTTON_POSITIVE).setOnClickListener {
            val input = parseOptions(interval, retained, capacity, encrypted, password, repeat)
            if (input != null) {
                dialog.dismiss()
                perform {
                    withContext(Dispatchers.IO) { scheduler.configure(view, directory, input) }
                    showMessage(R.string.backup_schedule_saved)
                }
            }
        }
    }

    private fun field(container: LinearLayout, label: Int, mode: Int, max: Int): EditText =
        EditText(activity).apply {
            setHint(label)
            inputType = mode
            filters = arrayOf(InputFilter.LengthFilter(max))
            if (mode and InputType.TYPE_TEXT_VARIATION_PASSWORD != 0) {
                importantForAutofill = android.view.View.IMPORTANT_FOR_AUTOFILL_NO
            }
            container.addView(this)
        }

    private fun parseOptions(
        interval: EditText,
        retained: EditText,
        capacity: EditText,
        encrypted: CheckBox,
        password: EditText,
        repeat: EditText,
    ): ScheduleSettings? {
        val hours = interval.text.toString().toIntOrNull()
        val copies = retained.text.toString().toIntOrNull()
        val rawCapacity = capacity.text.toString()
        val mib = rawCapacity.toLongOrNull()
        val secret = password.text.toString()
        return when {
            hours == null || hours !in 1..720 -> invalid(interval)
            copies == null || copies !in 1..365 -> invalid(retained)
            rawCapacity.isNotBlank() && (mib == null || mib !in 1..Long.MAX_VALUE / MIB) -> invalid(capacity)
            encrypted.isChecked && (secret != repeat.text.toString() || secret.toByteArray(Charsets.UTF_8).size !in 12..1024) -> {
                password.error = activity.getString(R.string.backup_password_invalid)
                null
            }
            else -> ScheduleSettings(hours, copies, mib?.times(MIB), secret.takeIf { encrypted.isChecked })
        }
    }

    private fun invalid(field: EditText): Nothing? {
        field.error = activity.getString(R.string.backup_schedule_invalid)
        return null
    }

    private fun perform(action: suspend () -> Unit) {
        activity.lifecycleScope.launch {
            try {
                action()
            } catch (_: IOException) {
                showMessage(R.string.backup_failed)
            } catch (_: SecurityException) {
                showMessage(R.string.storage_grant_unavailable)
            } catch (_: BackupException.Unknown) {
                showMessage(R.string.backup_schedule_recovery)
            } catch (_: BackupException) {
                showMessage(R.string.backup_failed)
            }
        }
    }
}
