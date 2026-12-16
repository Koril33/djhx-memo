package app.djhx.memo

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.selection.toggleable
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp

/** 只呈现当前任务的选项；文档授权、验证、恢复确认和取消仍由 Activity 的 BackupFiles 持有。 */
@Composable
internal fun BackupActions(page: SettingsPage, access: DataSettingsAccess, navigate: (SettingsPage) -> Unit) {
    val files = LocalBackupFiles.current ?: return
    val available = access.canUseBackupFiles
    Column(verticalArrangement = Arrangement.spacedBy(16.dp)) {
        when (page) {
            SettingsPage.CREATE -> CreateBackup(files, available)
            SettingsPage.RESTORE -> RestoreBackup(files, available)
            else -> {
                SettingsGroup {
                    SettingsRow(R.drawable.ic_ui_file_output, stringResource(R.string.backup_create), available) {
                        navigate(SettingsPage.CREATE)
                    }
                    LocalBackupSchedule.current?.let { scheduler ->
                        SettingsDivider()
                        SettingsRow(
                            R.drawable.ic_ui_calendar_clock,
                            stringResource(R.string.backup_schedule_title),
                            access.canConfigure,
                            onClick = scheduler::show
                        )
                    }
                    SettingsDivider()
                    SettingsRow(R.drawable.ic_ui_list_checks, stringResource(R.string.backup_verify), available) {
                        files.chooseInput(false)
                    }
                    SettingsDivider()
                    SettingsRow(R.drawable.ic_ui_rotate_ccw, stringResource(R.string.backup_restore), available) {
                        navigate(SettingsPage.RESTORE)
                    }
                }
                BackupHint(R.string.settings_backup_system)
            }
        }
        if (files.cancellable) {
            TextButton(onClick = files::cancel) { Text(stringResource(R.string.cancel)) }
        }
    }
}

@Composable
private fun CreateBackup(files: BackupFiles, enabled: Boolean) {
    var encrypted by rememberSaveable { mutableStateOf(false) }
    var preferences by rememberSaveable { mutableStateOf(false) }
    var incomplete by rememberSaveable { mutableStateOf(false) }
    SettingsGroup {
        BackupOption(R.string.backup_encrypt, encrypted, enabled) { encrypted = it }
        if (!encrypted) BackupHint(R.string.backup_plain_contents)
        SettingsDivider()
        BackupOption(R.string.backup_preferences, preferences, enabled) { preferences = it }
        SettingsDivider()
        BackupOption(R.string.backup_incomplete, incomplete, enabled) { incomplete = it }
        if (incomplete) BackupHint(R.string.settings_backup_warning)
    }
    Button(onClick = { files.chooseExport(encrypted, preferences, incomplete) }, enabled = enabled) {
        Text(stringResource(if (encrypted) R.string.settings_backup_next else R.string.settings_backup_location))
    }
}

@Composable
private fun RestoreBackup(files: BackupFiles, enabled: Boolean) {
    var preferences by rememberSaveable { mutableStateOf(false) }
    BackupHint(R.string.settings_restore_info)
    SettingsGroup {
        BackupOption(R.string.backup_restore_preferences, preferences, enabled) { preferences = it }
    }
    Button(onClick = { files.chooseInput(true, preferences) }, enabled = enabled) {
        Text(stringResource(R.string.settings_backup_select))
    }
}

@Composable
private fun BackupHint(label: Int) {
    Text(
        stringResource(label),
        Modifier.padding(start = 16.dp, end = 16.dp, bottom = 12.dp),
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        style = MaterialTheme.typography.bodySmall
    )
}

@Composable
private fun BackupOption(label: Int, checked: Boolean, enabled: Boolean, update: (Boolean) -> Unit) {
    Row(
        Modifier.fillMaxWidth().heightIn(min = 56.dp).toggleable(checked, enabled, Role.Checkbox, update)
            .padding(horizontal = 16.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp)
    ) {
        Text(stringResource(label), Modifier.weight(1f))
        Checkbox(checked, onCheckedChange = null, enabled = enabled)
    }
}
