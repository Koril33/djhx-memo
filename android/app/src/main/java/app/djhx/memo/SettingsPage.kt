package app.djhx.memo

import androidx.compose.foundation.layout.*
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import org.json.JSONObject

internal enum class SettingsPage(val title: Int) {
    OVERVIEW(R.string.settings_short),
    SPACES(R.string.settings_spaces),
    DEVICES(R.string.settings_devices),
    BACKUP(R.string.settings_backup),
    CREATE(R.string.backup_create),
    RESTORE(R.string.backup_restore),
    TRANSFER(R.string.settings_transfer),
    STORAGE(R.string.settings_storage),
    UPDATES(R.string.update_title);

    companion object {
        fun fromEntry(entry: String) = when (entry) {
            "spaces" -> SPACES
            "devices" -> DEVICES
            "data", "transfer" -> TRANSFER
            "updates" -> UPDATES
            else -> OVERVIEW
        }
    }
}

@Composable
internal fun SettingsOverview(model: MemoModel, navigate: (SettingsPage) -> Unit, about: () -> Unit) {
    val profile = model.state.optJSONObject("profile")
    val sync = model.state.optJSONObject("sync")
    val account = profile?.optString("kind") == "account"
    val status = when {
        profile?.optBoolean("read_only") == true -> stringResource(R.string.preserved_readonly)
        account -> spaceSyncLabel(sync)
        else -> null
    }
    val enabled = !model.busy
    Column(verticalArrangement = Arrangement.spacedBy(16.dp)) {
        SettingsGroup {
            SettingsRow(
                when {
                    !account -> R.drawable.ic_ui_file_text
                    sync?.optString("state") == "synced" && sync.nullableString("last_success") != null -> R.drawable.ic_ui_cloud_check
                    else -> R.drawable.ic_ui_cloud
                },
                stringResource(R.string.settings_spaces),
                enabled,
                summary = listOfNotNull(shortProfileLabel(profile), status).joinToString(" · "),
                prominent = true
            ) { navigate(SettingsPage.SPACES) }
            SettingsDivider()
            SettingsRow(R.drawable.ic_ui_smartphone, stringResource(R.string.settings_devices), enabled) {
                navigate(SettingsPage.DEVICES)
            }
        }
        DisplayPreferencesGroup()
        SettingsGroup(R.string.settings_data) {
            SettingsRow(R.drawable.ic_ui_archive, stringResource(R.string.settings_backup), enabled) {
                navigate(SettingsPage.BACKUP)
            }
            SettingsDivider()
            SettingsRow(R.drawable.ic_ui_arrow_down_up, stringResource(R.string.settings_transfer), enabled) {
                navigate(SettingsPage.TRANSFER)
            }
            SettingsDivider()
            SettingsRow(R.drawable.ic_ui_hard_drive, stringResource(R.string.settings_storage), enabled) {
                navigate(SettingsPage.STORAGE)
            }
        }
        SettingsGroup(R.string.settings_app) {
            SettingsRow(
                R.drawable.ic_ui_download,
                stringResource(R.string.update_title),
                enabled,
                "v" + BuildConfig.VERSION_NAME
            ) {
                navigate(SettingsPage.UPDATES)
            }
            SettingsDivider()
            SettingsRow(
                R.drawable.ic_ui_info,
                stringResource(R.string.about_app, stringResource(R.string.app_name)),
                onClick = about
            )
        }
    }
}

@Composable
internal fun spaceSyncLabel(sync: JSONObject?): String =
    if (sync?.optString("state") == "synced" && sync.nullableString("last_success") == null) {
        stringResource(R.string.not_yet_synced)
    } else {
        cloudLabel(sync)
    }

@Composable
internal fun SyncSummary(sync: JSONObject?) {
    val last = sync?.nullableString("last_success")
    Column(Modifier.padding(16.dp)) {
        Text(spaceSyncLabel(sync), style = MaterialTheme.typography.bodyLarge)
        if (sync?.optString("state") != "synced") {
            Text(
                if (last == null) {
                    stringResource(R.string.not_yet_synced)
                } else {
                    stringResource(R.string.settings_recent_sync, formattedTime(last))
                },
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                style = MaterialTheme.typography.bodySmall
            )
        }
    }
}

@Composable
private fun DisplayPreferencesGroup() {
    val store = LocalPresentation.current
    val prefs = store.preferences
    val enabled = LocalPreferenceFiles.current?.busy != true
    val system = "system" to stringResource(R.string.follow_system)
    SettingsGroup(R.string.tab_display) {
        SettingsChoice(
            if (LocalDarkAppearance.current) R.drawable.ic_ui_moon else R.drawable.ic_ui_sun,
            R.string.appearance,
            prefs.theme,
            listOf(
                system,
                "light" to stringResource(R.string.theme_light),
                "dark" to stringResource(R.string.theme_dark)
            ),
            enabled
        ) { store.update(prefs.copy(theme = it)) }
        SettingsDivider()
        SettingsChoice(
            R.drawable.ic_ui_languages,
            R.string.language,
            prefs.language,
            listOf(
                system,
                "zh-CN" to stringResource(R.string.language_zh),
                "en" to stringResource(R.string.language_en)
            ),
            enabled
        ) { store.update(prefs.copy(language = it)) }
        SettingsDivider()
        SettingsChoice(
            R.drawable.ic_ui_clock_3,
            R.string.time_zone,
            prefs.timeZone,
            listOf(
                "Asia/Shanghai" to stringResource(R.string.zone_shanghai),
                "UTC" to stringResource(R.string.zone_utc),
                system
            ),
            enabled,
            displayValue = if (prefs.timeZone == "Asia/Shanghai") stringResource(R.string.settings_shanghai) else null
        ) { store.update(prefs.copy(timeZone = it)) }
    }
}

@Composable
internal fun PreferenceFileActions() {
    val files = LocalPreferenceFiles.current ?: return
    SettingsGroup(R.string.settings_pref_files) {
        SettingsRow(
            R.drawable.ic_ui_file_input,
            stringResource(R.string.preferences_import),
            !files.busy,
            onClick = files::pickImport
        )
        SettingsDivider()
        SettingsRow(
            R.drawable.ic_ui_file_output,
            stringResource(R.string.preferences_export),
            !files.busy,
            onClick = files::pickExport
        )
    }
}

/** 暂停和失败的首次初始化同样尚未完成。切换数据集与手动备份共用限制，查看设置不受此限制。 */
internal class DataSettingsAccess(modelBusy: Boolean, bootstrapPending: Boolean, filesBusy: Boolean) {
    val canConfigure = !modelBusy
    val canUseBackupFiles = canConfigure && !bootstrapPending && !filesBusy
}

@Composable
internal fun StorageActions(access: DataSettingsAccess) {
    SettingsGroup {
        LocalStorageInventory.current?.let {
            SettingsRow(
                R.drawable.ic_ui_hard_drive,
                stringResource(R.string.storage_overview),
                access.canConfigure,
                onClick = it
            )
        }
        LocalStorageInspection.current?.let {
            SettingsDivider()
            SettingsRow(
                R.drawable.ic_ui_search,
                stringResource(R.string.storage_inspection),
                access.canConfigure,
                onClick = it
            )
        }
        LocalBackupFiles.current?.let {
            SettingsDivider()
            SettingsRow(
                R.drawable.ic_ui_database,
                stringResource(R.string.backup_switch_dataset),
                access.canUseBackupFiles,
                onClick = it::chooseDataset
            )
        }
    }
}
