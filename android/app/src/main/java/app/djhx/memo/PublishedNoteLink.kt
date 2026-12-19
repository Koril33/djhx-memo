package app.djhx.memo

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.ClipboardManager
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.delay

/** A single confirmed link. The caller owns permissions, network requests and confirmation. */
@Composable
internal fun PublishedNoteLink(
    url: String,
    expires: String,
    canRotate: Boolean,
    showImageDetails: Boolean,
    onRefresh: () -> Unit,
    onRotate: () -> Unit,
    onRevoke: () -> Unit
) {
    val colors = MaterialTheme.colorScheme
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Text(
                    stringResource(R.string.share_active),
                    style = MaterialTheme.typography.titleSmall,
                    color = colors.primary
                )
                Text(expires, style = MaterialTheme.typography.bodySmall, color = colors.onSurfaceVariant)
            }
            CompositionLocalProvider(LocalContentColor provides colors.onSurfaceVariant) {
                MemoIconButton(R.drawable.ic_ui_refresh_cw, stringResource(R.string.share_refresh), onClick = onRefresh)
            }
        }
        // A replacement grant must not inherit the preceding URL's selection, toolbar or feedback.
        key(url) { LinkAddress(url) }
        Text(
            stringResource(R.string.share_follow),
            style = MaterialTheme.typography.bodySmall,
            color = colors.onSurfaceVariant
        )
        if (showImageDetails) {
            var details by remember(url) { mutableStateOf(false) }
            TextButton(onClick = { details = !details }) {
                Text(stringResource(R.string.share_image_details))
            }
            if (details) {
                Text(
                    stringResource(R.string.share_images_hint),
                    style = MaterialTheme.typography.bodySmall,
                    color = colors.onSurfaceVariant
                )
            }
        }
        LinkActions(canRotate, onRotate, onRevoke)
    }
}

@Composable
private fun LinkAddress(url: String) {
    val context = LocalContext.current
    val colors = MaterialTheme.colorScheme
    var value by remember { mutableStateOf(TextFieldValue(url)) }
    var feedback by remember { mutableStateOf<Int?>(null) }
    val copied = feedback == R.string.share_copied
    LaunchedEffect(feedback) {
        if (copied) {
            delay(2000)
            feedback = null
        }
    }
    // Compose routes the selection toolbar and keyboard copy through this local.
    // Keep partial copies sensitive too, without reading the system clipboard.
    val selectionClipboard = remember(context) {
        object : ClipboardManager {
            override fun getText(): AnnotatedString? = null
            override fun setText(annotatedString: AnnotatedString) {
                feedback = if (copyShare(context, annotatedString.text)) null else R.string.share_copy_failed
            }
        }
    }
    Row(
        Modifier.fillMaxWidth().background(colors.surfaceVariant, RoundedCornerShape(12.dp))
            .padding(start = 12.dp, end = 2.dp, top = 2.dp, bottom = 2.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        CompositionLocalProvider(LocalClipboardManager provides selectionClipboard) {
            BasicTextField(
                value = value,
                onValueChange = { value = value.copy(selection = it.selection) },
                modifier = Modifier.weight(1f),
                readOnly = true,
                singleLine = true,
                textStyle = MaterialTheme.typography.bodyLarge.copy(
                    color = colors.onSurface,
                    fontWeight = FontWeight.Medium,
                    letterSpacing = 0.sp,
                    textDirection = TextDirection.Ltr
                ),
                decorationBox = { field ->
                    Box(Modifier.heightIn(min = 48.dp), contentAlignment = Alignment.CenterStart) { field() }
                }
            )
        }
        CompositionLocalProvider(LocalContentColor provides colors.primary) {
            Box(Modifier.semantics { liveRegion = LiveRegionMode.Polite }) {
                MemoIconButton(
                    if (copied) R.drawable.ic_ui_check else R.drawable.ic_ui_copy,
                    stringResource(if (copied) R.string.share_copied else R.string.share_copy)
                ) {
                    feedback = if (copyShare(context, url)) R.string.share_copied else R.string.share_copy_failed
                }
            }
        }
    }
    if (feedback == R.string.share_copy_failed) {
        Text(
            stringResource(R.string.share_copy_failed),
            modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite },
            style = MaterialTheme.typography.bodySmall,
            color = colors.error
        )
    }
}

@Composable
private fun LinkActions(canRotate: Boolean, onRotate: () -> Unit, onRevoke: () -> Unit) {
    val rotate = stringResource(R.string.share_rotate)
    val stop = stringResource(R.string.share_revoke)
    val measurer = rememberTextMeasurer()
    val style = MaterialTheme.typography.labelLarge
    val widest = maxOf(measurer.measure(rotate, style).size.width, measurer.measure(stop, style).size.width)
    val required = with(LocalDensity.current) {
        2 * (widest + 2 * actionInset.roundToPx()) + 1.dp.roundToPx()
    }
    Column {
        HorizontalDivider()
        BoxWithConstraints(Modifier.fillMaxWidth().padding(top = 4.dp)) {
            val stacked = canRotate && constraints.maxWidth < required
            if (stacked) {
                Column {
                    LinkAction(rotate, Modifier.fillMaxWidth(), false, onRotate)
                    LinkAction(stop, Modifier.fillMaxWidth(), true, onRevoke)
                }
            } else {
                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                    if (canRotate) {
                        LinkAction(rotate, Modifier.weight(1f), false, onRotate)
                        VerticalDivider(Modifier.height(18.dp))
                    }
                    LinkAction(stop, Modifier.weight(1f), true, onRevoke)
                }
            }
        }
    }
}

private val actionInset = 10.dp

@Composable
private fun LinkAction(label: String, modifier: Modifier, destructive: Boolean, onClick: () -> Unit) {
    val colors = MaterialTheme.colorScheme
    TextButton(
        modifier = modifier.heightIn(min = 48.dp),
        contentPadding = PaddingValues(horizontal = actionInset, vertical = 8.dp),
        colors = ButtonDefaults.textButtonColors(contentColor = if (destructive) colors.error else colors.primary),
        onClick = onClick
    ) {
        Text(label, textAlign = TextAlign.Center)
    }
}
