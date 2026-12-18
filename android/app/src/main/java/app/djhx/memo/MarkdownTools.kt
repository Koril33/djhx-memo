package app.djhx.memo

import android.view.inputmethod.BaseInputConnection
import android.widget.EditText
import android.widget.Toast
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.unit.dp

/** Keep actions in EditText so clipboard, hardware keys and toolbar use one native undo history. */
@Composable
internal fun MarkdownTools(editor: EditText?, enabled: Boolean) {
    val active = enabled && editor != null
    val color = MaterialTheme.colorScheme
    HorizontalDivider(color = color.outlineVariant)
    Row(Modifier.fillMaxWidth().heightIn(min = 48.dp), verticalAlignment = Alignment.CenterVertically) {
        for (undo in listOf(true, false)) {
            IconButton(onClick = { editor?.applyHistory(undo) }, enabled = active) {
                Icon(
                    painterResource(R.drawable.ic_edit_undo),
                    stringResource(if (undo) R.string.tool_undo else R.string.tool_redo),
                    Modifier.size(21.dp).graphicsLayer { scaleX = if (undo) 1f else -1f }
                )
            }
        }
        VerticalDivider(Modifier.height(24.dp), color = color.outlineVariant)
        Row(Modifier.weight(1f).horizontalScroll(rememberScrollState())) {
            for (tool in FormatTool.entries) {
                if (tool == FormatTool.TITLE) {
                    HeadingPicker(active) { editor?.format(tool, it) }
                } else {
                    val description = stringResource(tool.label)
                    IconButton(enabled = active, onClick = { editor?.format(tool, 0) }) {
                        if (tool == FormatTool.LINK) {
                            Icon(painterResource(R.drawable.ic_ui_link_2), description, Modifier.size(19.dp))
                        } else {
                            Text(
                                tool.glyph,
                                style = MaterialTheme.typography.titleMedium,
                                modifier = Modifier.clearAndSetSemantics { contentDescription = description },
                                fontWeight = if (tool == FormatTool.BOLD) FontWeight.Bold else FontWeight.Medium,
                                fontStyle = if (tool == FormatTool.ITALIC) FontStyle.Italic else FontStyle.Normal,
                                textDecoration = if (tool == FormatTool.STRIKE) TextDecoration.LineThrough else null
                            )
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun HeadingPicker(enabled: Boolean, select: (Int) -> Unit) {
    var open by remember { mutableStateOf(false) }
    val title = stringResource(R.string.tool_heading)
    Box {
        IconButton(enabled = enabled, onClick = { open = true }) {
            Text(
                "H⌄",
                style = MaterialTheme.typography.titleMedium,
                modifier = Modifier.clearAndSetSemantics { contentDescription = title }
            )
        }
        DropdownMenu(expanded = open && enabled, onDismissRequest = { open = false }) {
            for (level in 0..6) {
                val label = if (level == 0) {
                    stringResource(R.string.tool_heading_plain)
                } else {
                    stringResource(R.string.tool_heading_level, level)
                }
                DropdownMenuItem(text = { Text(label) }, onClick = {
                    open = false
                    select(level)
                })
            }
        }
    }
}

private fun EditText.canApplyTool(): Boolean = isEnabled && isShown &&
    BaseInputConnection.getComposingSpanStart(text) < 0

internal fun allowHistory(view: EditText, composing: Boolean): Boolean = !composing && view.canApplyTool()

internal fun EditText.applyHistory(undo: Boolean) {
    if (!canApplyTool()) return
    val before = text.toString()
    onTextContextMenuItem(if (undo) android.R.id.undo else android.R.id.redo)
    if (before == text.toString()) feedback(R.string.tool_empty)
}

private fun EditText.feedback(resource: Int) {
    Toast.makeText(context, resource, Toast.LENGTH_SHORT).show()
}

private fun EditText.format(tool: FormatTool, heading: Int) {
    if (!canApplyTool()) return
    val from = minOf(selectionStart, selectionEnd)
    val to = maxOf(selectionStart, selectionEnd)
    val plan = markdownEdit(text.toString(), from, to, tool, heading, context.getString(R.string.tool_header))
        ?: return feedback(R.string.tool_rejected)
    if (text.substring(plan.start, plan.end) == plan.replacement) return
    requestFocus()
    beginBatchEdit()
    try {
        text.replace(plan.start, plan.end, plan.replacement)
        setSelection(plan.selectFrom, plan.selectTo)
    } finally {
        endBatchEdit()
    }
    post { if (isShown && selectionEnd >= 0) bringPointIntoView(selectionEnd) }
}

internal fun EditText.consumeHistoryKey(keyCode: Int, event: android.view.KeyEvent, composing: Boolean): Boolean {
    if (!event.isCtrlPressed || keyCode !in listOf(android.view.KeyEvent.KEYCODE_Z, android.view.KeyEvent.KEYCODE_Y)) return false
    if (allowHistory(this, composing)) applyHistory(keyCode == android.view.KeyEvent.KEYCODE_Z && !event.isShiftPressed)
    return true
}
