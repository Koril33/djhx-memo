package app.djhx.memo

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.*
import androidx.compose.ui.unit.dp

/** 同一组内只分隔相邻选项，保留整行的触控区。 */
@Composable
internal fun SettingsGroup(title: Int? = null, content: @Composable ColumnScope.() -> Unit) {
    Column(Modifier.fillMaxWidth()) {
        if (title != null) {
            Text(
                stringResource(title),
                Modifier.padding(start = 16.dp, bottom = 6.dp).semantics { heading() },
                color = MaterialTheme.colorScheme.primary,
                style = MaterialTheme.typography.labelLarge
            )
        }
        Surface(shape = RoundedCornerShape(18.dp), color = MaterialTheme.colorScheme.surface) {
            Column(Modifier.fillMaxWidth(), content = content)
        }
    }
}

@Composable
internal fun SettingsDivider() {
    HorizontalDivider(Modifier.padding(start = 52.dp), color = MaterialTheme.colorScheme.outlineVariant)
}

/** 标题、当前值和可选摘要。窄屏与大字下将值放在标题下方，长内容允许换行。 */
@Composable
internal fun SettingsRow(
    icon: Int,
    label: String,
    enabled: Boolean = true,
    value: String? = null,
    summary: String? = null,
    dropdown: Boolean = false,
    expanded: Boolean? = null,
    prominent: Boolean = false,
    onClick: () -> Unit
) {
    val scheme = MaterialTheme.colorScheme
    val config = LocalConfiguration.current
    val stacked = config.screenWidthDp < 380 || config.fontScale > 1.1f
    val state = expanded?.let { stringResource(if (it) R.string.settings_expanded else R.string.settings_collapsed) }
    val secondary = scheme.onSurfaceVariant
    Row(
        Modifier.fillMaxWidth().heightIn(min = if (prominent) 76.dp else 52.dp)
            .clickable(enabled, role = Role.Button, onClick = onClick)
            .semantics { if (state != null) stateDescription = state }
            .padding(horizontal = 16.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp)
    ) {
        if (prominent) {
            Surface(color = scheme.primaryContainer, shape = RoundedCornerShape(24.dp)) {
                Box(Modifier.size(44.dp), contentAlignment = Alignment.Center) {
                    MemoIcon(icon, tint = scheme.primary)
                }
            }
        } else {
            MemoIcon(icon, tint = secondary)
        }
        Column(Modifier.weight(1f)) {
            Text(
                label,
                style = if (prominent) MaterialTheme.typography.titleMedium else MaterialTheme.typography.bodyLarge
            )
            if (summary != null) Text(summary, style = MaterialTheme.typography.bodySmall, color = secondary)
            if (stacked && value != null) Text(value, style = MaterialTheme.typography.bodyMedium, color = secondary)
        }
        if (!stacked && value != null) {
            Text(
                value,
                Modifier.widthIn(max = 164.dp),
                style = MaterialTheme.typography.bodyMedium,
                color = secondary
            )
        }
        val angle = when {
            expanded == true -> 180f
            dropdown || expanded != null -> 0f
            else -> -90f
        }
        Box(Modifier.size(18.dp).rotate(angle)) {
            MemoIcon(R.drawable.ic_ui_chevron_down, tint = secondary)
        }
    }
}

/** 使用原有偏好值作选择键，菜单随应用语言刷新，不以翻译文本判断选中项。 */
@Composable
internal fun SettingsChoice(
    icon: Int,
    label: Int,
    selected: String,
    options: List<Pair<String, String>>,
    enabled: Boolean,
    displayValue: String? = null,
    onSelect: (String) -> Unit
) {
    val context = LocalContext.current
    val configuration = LocalConfiguration.current
    var open by remember(enabled) { mutableStateOf(false) }
    Box {
        SettingsRow(
            icon,
            stringResource(label),
            enabled,
            value = displayValue ?: options.firstOrNull { it.first == selected }?.second,
            dropdown = true
        ) { open = true }
        DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            CompositionLocalProvider(LocalContext provides context, LocalConfiguration provides configuration) {
                options.forEach { (key, name) ->
                    DropdownMenuItem(
                        text = { Text(name) },
                        modifier = Modifier.semantics { this.selected = key == selected },
                        trailingIcon = {
                            if (key == selected) {
                                MemoIcon(R.drawable.ic_ui_check, tint = MaterialTheme.colorScheme.primary)
                            }
                        },
                        onClick = {
                            open = false
                            onSelect(key)
                        }
                    )
                }
            }
        }
    }
}
