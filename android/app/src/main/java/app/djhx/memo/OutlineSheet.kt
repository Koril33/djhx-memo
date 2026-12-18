package app.djhx.memo

import android.widget.EditText
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.positionInWindow
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp

internal data class OutlineRow(val heading: OutlineHeading, val depth: Int, val parent: Boolean)

// The first heading may be H2 and levels can jump. Indent by actual ancestors, not raw level.
internal fun outlineRows(headings: List<OutlineHeading>, collapsed: Set<Int>): List<OutlineRow> = buildList {
    val parents = mutableListOf<OutlineHeading>()
    headings.forEachIndexed { index, h ->
        while (parents.isNotEmpty() && parents.last().level >= h.level) parents.removeAt(parents.lastIndex)
        val parent = (headings.getOrNull(index + 1)?.level ?: 0) > h.level
        if (parents.none { it.line in collapsed }) add(OutlineRow(h, parents.size, parent))
        if (parent) parents.add(h)
    }
}

internal fun EditText?.outlineLine(): Int {
    val editor = this ?: return 0
    val layout = editor.layout ?: return 0
    val visible = android.graphics.Rect()
    if (!editor.getLocalVisibleRect(visible)) return 0
    val top = visible.top - editor.totalPaddingTop
    val caret = editor.selectionEnd.coerceIn(0, editor.length())
    val caretY = layout.getLineTop(layout.getLineForOffset(caret))
    val offset = if (editor.hasFocus() && caretY in top until top + visible.height()) {
        caret
    } else {
        layout.getLineStart(layout.getLineForVertical(top.coerceAtLeast(0)))
    }
    return (0 until offset).count { editor.text[it] == '\n' }
}

// Query live coordinates only when opening the sheet. No extra state changes on each scroll.
internal class PreviewOutline {
    var pane: LayoutCoordinates? = null
    val headings = mutableMapOf<Int, LayoutCoordinates>()

    fun currentLine(): Int {
        val view = pane?.takeIf { it.isAttached } ?: return 0
        val top = view.positionInWindow().y + view.size.height * 0.2f
        return headings.filterValues { it.isAttached && it.positionInWindow().y <= top }.keys.maxOrNull() ?: 0
    }
}

internal val LocalPreviewOutline = compositionLocalOf<PreviewOutline?> { null }

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun OutlineSheet(
    headings: List<OutlineHeading>,
    line: Int,
    onHeadingClick: (OutlineHeading) -> Unit,
    onDismiss: () -> Unit
) {
    val state = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    var collapsed by remember(headings) { mutableStateOf(emptySet<Int>()) }
    val rows = remember(headings, collapsed) { outlineRows(headings, collapsed) }
    val active = headings.indexOfLast { it.line <= line }
    val current = headings.getOrNull(active)?.line
    val list = rememberLazyListState()
    LaunchedEffect(headings, active) { if (active >= 0) list.scrollToItem((active - 1).coerceAtLeast(0)) }
    ModalBottomSheet(
        onDismissRequest = onDismiss,
        sheetState = state,
        containerColor = MaterialTheme.colorScheme.surface
    ) {
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 20.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            Text(
                stringResource(R.string.outline_title),
                Modifier.weight(1f),
                style = MaterialTheme.typography.titleLarge
            )
            MemoIconButton(R.drawable.ic_ui_x, stringResource(R.string.close), onClick = onDismiss)
        }
        if (rows.isEmpty()) {
            Box(Modifier.fillMaxWidth().padding(32.dp), contentAlignment = Alignment.Center) {
                Text(stringResource(R.string.outline_empty), color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        } else {
            LazyColumn(
                Modifier.fillMaxWidth().weight(1f, fill = false).padding(horizontal = 12.dp),
                state = list,
                contentPadding = PaddingValues(bottom = 20.dp)
            ) {
                items(rows, key = { it.heading.line }) { row ->
                    val id = row.heading.line
                    OutlineItem(row, current == id, id in collapsed, { onHeadingClick(row.heading) }) {
                        collapsed = if (id in collapsed) collapsed - id else collapsed + id
                    }
                }
            }
        }
    }
}

@Composable
private fun OutlineItem(row: OutlineRow, active: Boolean, folded: Boolean, jump: () -> Unit, toggle: () -> Unit) {
    val colors = MaterialTheme.colorScheme
    val title = row.heading.label
    Row(
        Modifier.fillMaxWidth().clip(MaterialTheme.shapes.medium)
            .background(if (active) colors.primary.copy(alpha = 0.11f) else colors.surface)
            .padding(start = (row.depth * 16).dp, end = 12.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        if (row.parent) {
            val description = stringResource(if (folded) R.string.expand_section else R.string.collapse_section, title)
            IconButton(
                onClick = toggle,
                modifier = Modifier.size(48.dp).semantics { contentDescription = description }
            ) {
                MemoIcon(
                    R.drawable.ic_ui_chevron_down,
                    Modifier.size(18.dp).rotate(if (folded) -90f else 0f),
                    tint = colors.onSurfaceVariant
                )
            }
        }
        Box(
            Modifier.weight(1f).heightIn(min = 48.dp).semantics { selected = active }.clickable(onClick = jump)
                .padding(start = if (row.parent) 0.dp else 48.dp, top = 6.dp, bottom = 6.dp),
            contentAlignment = Alignment.CenterStart
        ) {
            Text(
                title,
                color = if (active) colors.primary else colors.onSurface,
                style = MaterialTheme.typography.bodyLarge,
                fontWeight = if (active || row.parent) FontWeight.SemiBold else FontWeight.Normal,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis
            )
        }
    }
}
