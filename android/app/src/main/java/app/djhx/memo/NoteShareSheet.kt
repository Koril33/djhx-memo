package app.djhx.memo

import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun ShareSheetWindow(onClose: () -> Unit, content: @Composable ColumnScope.() -> Unit) {
    val state = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    val context = LocalContext.current
    val configuration = LocalConfiguration.current
    ModalBottomSheet(
        onDismissRequest = onClose,
        sheetState = state,
        containerColor = MaterialTheme.colorScheme.surface
    ) {
        // The sheet has its own window, which otherwise restores the device language.
        CompositionLocalProvider(LocalContext provides context, LocalConfiguration provides configuration) {
            content()
        }
    }
}

@Composable
internal fun NoteShareSheet(
    model: MemoModel,
    binding: ShareBinding?,
    hasImages: Boolean,
    options: CopyPreferences,
    busy: Boolean,
    failed: Boolean,
    current: Boolean,
    onChange: (CopyPreferences) -> Unit,
    act: (Boolean) -> Unit,
    onClose: () -> Unit
) {
    val colors = MaterialTheme.colorScheme
    var link by remember(binding) { mutableStateOf<ShareTarget?>(null) }
    val title = model.selected?.optString("title").orEmpty()
    ShareSheetWindow(onClose) {
        Row(Modifier.fillMaxWidth().padding(horizontal = 20.dp), verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text(
                    stringResource(if (binding == null) R.string.note_copy else R.string.share_note),
                    style = MaterialTheme.typography.titleLarge
                )
                if (title.isNotBlank()) {
                    Text(
                        title,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        color = colors.onSurfaceVariant,
                        style = MaterialTheme.typography.bodyMedium
                    )
                }
            }
            MemoIconButton(R.drawable.ic_ui_x, stringResource(R.string.close), onClick = onClose)
        }
        if (binding != null) {
            Row(Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 8.dp)) {
                ShareTab(R.string.note_copy_link, link != null, !busy) {
                    if (link == null) link = model.shareNoteTarget(binding)
                }
                ShareTab(R.string.note_copy, link == null, !busy) { link = null }
            }
        }
        val target = link
        if (!current) {
            Text(
                stringResource(R.string.copy_changed),
                Modifier.padding(20.dp),
                color = colors.onSurfaceVariant
            )
        } else if (target != null) {
            val confirmed = model.shareNoteTarget(target.binding)
            SharePanel(model, confirmed ?: target, onClose)
        } else {
            CopyOptions(hasImages, options, busy, failed, onChange, act)
        }
    }
}

@Composable
private fun RowScope.ShareTab(label: Int, active: Boolean, enabled: Boolean, select: () -> Unit) {
    val colors = MaterialTheme.colorScheme
    Column(
        Modifier.weight(1f).selectable(active, enabled, Role.Tab, select),
        horizontalAlignment = Alignment.CenterHorizontally
    ) {
        Box(Modifier.heightIn(min = 48.dp), contentAlignment = Alignment.Center) {
            Text(
                stringResource(label),
                textAlign = TextAlign.Center,
                style = MaterialTheme.typography.titleSmall,
                color = if (active) colors.primary else colors.onSurfaceVariant
            )
        }
        HorizontalDivider(thickness = 2.dp, color = if (active) colors.primary else colors.outlineVariant)
    }
}

@Composable
private fun CopyOptions(
    hasImages: Boolean,
    options: CopyPreferences,
    busy: Boolean,
    failed: Boolean,
    change: (CopyPreferences) -> Unit,
    act: (Boolean) -> Unit
) {
    val colors = MaterialTheme.colorScheme
    val formats = NoteCopyKind.entries.filter { it != NoteCopyKind.ZIP || hasImages }
    Column(
        Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(20.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp)
    ) {
        Text(
            stringResource(R.string.note_copy_info),
            style = MaterialTheme.typography.bodySmall,
            color = colors.onSurfaceVariant
        )
        Text(stringResource(R.string.copy_format), style = MaterialTheme.typography.labelLarge)
        ShareSegments(formats.map { it.name }, formats.indexOf(options.kind), !busy) {
            change(options.copy(kind = formats[it]))
        }
        if (options.kind == NoteCopyKind.PNG) {
            Text(stringResource(R.string.copy_appearance), style = MaterialTheme.typography.labelLarge)
            ShareSegments(
                listOf(
                    R.string.note_copy_auto,
                    R.string.note_copy_light,
                    R.string.note_copy_dark
                ).map { stringResource(it) },
                options.appearance.ordinal,
                !busy
            ) { change(options.copy(appearance = CopyAppearance.entries[it])) }
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                CopyToggle(R.string.note_copy_date, options.date, !busy) { change(options.copy(date = it)) }
                CopyToggle(R.string.note_copy_brand, options.brand, !busy) { change(options.copy(brand = it)) }
            }
        }
        val help = when (options.kind) {
            NoteCopyKind.TXT -> R.string.copy_txt_hint
            NoteCopyKind.MD -> if (hasImages) R.string.note_copy_source else R.string.copy_md_hint
            NoteCopyKind.ZIP -> R.string.note_copy_archive
            NoteCopyKind.PNG -> R.string.copy_png_hint
            NoteCopyKind.PDF -> R.string.copy_pdf_hint
        }
        Text(stringResource(help), style = MaterialTheme.typography.bodySmall, color = colors.onSurfaceVariant)
        if (failed) Text(stringResource(R.string.note_copy_error), color = colors.error)
        if (busy) LinearProgressIndicator(Modifier.fillMaxWidth())
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            OutlinedButton(
                enabled = !busy,
                onClick = { act(true) },
                modifier = Modifier.weight(1f).heightIn(min = 48.dp),
                contentPadding = PaddingValues(horizontal = 8.dp, vertical = 6.dp)
            ) { Text(stringResource(R.string.note_copy_save), textAlign = TextAlign.Center) }
            Button(
                enabled = !busy,
                onClick = { act(false) },
                modifier = Modifier.weight(1f).heightIn(min = 48.dp),
                contentPadding = PaddingValues(horizontal = 8.dp, vertical = 6.dp)
            ) { Text(stringResource(R.string.note_copy_send)) }
        }
    }
}

@Composable
private fun RowScope.CopyToggle(label: Int, checked: Boolean, enabled: Boolean, change: (Boolean) -> Unit) {
    Row(
        Modifier.weight(1f).heightIn(min = 48.dp).toggleable(checked, enabled, Role.Checkbox, change),
        verticalAlignment = Alignment.CenterVertically
    ) {
        Checkbox(checked, onCheckedChange = null, enabled = enabled)
        Spacer(Modifier.width(8.dp))
        Text(stringResource(label), style = MaterialTheme.typography.bodyMedium)
    }
}

@Composable
internal fun ShareSegments(labels: List<String>, selected: Int, enabled: Boolean = true, choose: (Int) -> Unit) {
    val colors = MaterialTheme.colorScheme
    val minimum = maxOf(48.dp, (42 * LocalDensity.current.fontScale).dp)
    BoxWithConstraints(
        Modifier.fillMaxWidth().clip(MaterialTheme.shapes.medium).background(colors.surfaceVariant.copy(alpha = 0.55f))
    ) {
        val width = maxOf((maxWidth - 6.dp) / labels.size, minimum)
        Row(Modifier.horizontalScroll(rememberScrollState()).padding(3.dp)) {
            labels.forEachIndexed { i, label ->
                val active = i == selected
                Box(
                    Modifier.width(width).heightIn(min = 48.dp).clip(MaterialTheme.shapes.small)
                        .background(if (active) colors.surface else Color.Transparent)
                        .selectable(
                            active,
                            enabled,
                            Role.RadioButton
                        ) { choose(i) }.padding(horizontal = 2.dp, vertical = 4.dp),
                    contentAlignment = Alignment.Center
                ) {
                    Text(
                        label,
                        textAlign = TextAlign.Center,
                        color = if (active) colors.primary else colors.onSurfaceVariant,
                        style = MaterialTheme.typography.labelLarge,
                        fontWeight = if (active) FontWeight.Bold else FontWeight.Medium
                    )
                }
            }
        }
    }
}
