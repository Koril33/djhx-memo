package app.djhx.memo

import android.graphics.Bitmap
import androidx.compose.foundation.Image
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.text.InlineTextContent
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.boundsInWindow
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInWindow
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.Placeholder
import androidx.compose.ui.text.PlaceholderVerticalAlign
import androidx.compose.ui.unit.em
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.Semaphore
import kotlinx.coroutines.sync.withLock
import uniffi.djhx_memo_core.LocalPreviewNode
import uniffi.djhx_memo_core.LocalPreviewObject
import org.commonmark.node.Image as MarkdownImage

/** Java's parser can authorize no image itself: it must match both Core offsets. */
internal fun imageOccurrence(node: MarkdownImage, source: String): Pair<Int, Int>? {
    val spans = node.sourceSpans
    if (spans.isEmpty()) return null
    val start = spans.first().inputIndex
    val end = spans.last().let { it.inputIndex + it.length }
    if (start !in source.indices || end !in (start + 1)..source.length || !source.startsWith("![", start)) return null
    var previous = start
    for (span in spans) {
        if (span.inputIndex < previous || span.length <= 0 || span.inputIndex > end - span.length) return null
        previous = span.inputIndex + span.length
    }
    return start to end
}

private const val PREVIEW_UNITS = 256
private const val BYTES_PER_UNIT = 25_600

internal fun previewUnits(bytes: Int): Int =
    ((bytes.coerceAtLeast(1) - 1) / BYTES_PER_UNIT + 1).coerceAtMost(PREVIEW_UNITS)

internal class AttachmentViewport(private val scroll: ScrollState) {
    var visibleBounds by mutableStateOf(Rect.Zero)
    val scrollY: Float get() = scroll.value.toFloat()

    // Capacity covers four 640x640 ARGB thumbnails. Share that budget by actual allocation:
    // many small pictures can all be visible, so a four-item gate would never let the fifth load.
    val decodedSlots = Semaphore(PREVIEW_UNITS)
    val decodeLock = Mutex()
}

internal data class PreviewOwner(
    val profileId: String?,
    val noteId: String?,
    val generation: String?,
    val selectionRevision: String?,
    val session: String?
)

internal class PreviewPages(
    val nodes: List<LocalPreviewNode>,
    private val revision: String?,
    val hint: Int = R.string.image_cannot_open,
    val retry: (() -> Unit)? = null
) {
    var opened by mutableStateOf<LocalPreviewNode?>(null)
    var showActions by mutableStateOf(false)

    // Downloads update the global attachment counter, including for unrelated notes.
    // Keep the viewer's grants until dismissal. A different owner replaces this entire frame.
    fun needsRefresh(latest: String?) = opened == null && latest != revision

    fun open(node: LocalPreviewNode, actions: Boolean) {
        showActions = actions
        opened = node
    }
}

internal class AttachmentRendering(
    val source: String,
    private val pages: PreviewPages,
    val viewport: AttachmentViewport,
    val decode: suspend (LocalPreviewObject) -> Bitmap?
) {
    private val ranges = pages.nodes.groupBy { it.start.toInt() to it.end.toInt() }

    fun node(image: MarkdownImage): LocalPreviewNode? = ranges[imageOccurrence(image, source)]?.singleOrNull()

    @Composable
    fun Standalone(node: LocalPreviewNode) {
        val width = node.width.toInt()
        val height = node.height.toInt()
        val layout = if (width in 1..2048 && height in 1..2048) {
            Modifier.widthIn(
                max = with(LocalDensity.current) { width.toDp() }
            ).fillMaxWidth().aspectRatio(width.toFloat() / height)
        } else {
            Modifier
        }
        PreviewImage(node, viewport, decode, pages.retry, layout) { actions -> pages.open(node, actions) }
    }

    fun inline(node: LocalPreviewNode): InlineTextContent = InlineTextContent(
        Placeholder(7.em, 5.em, PlaceholderVerticalAlign.TextCenter)
    ) {
        PreviewImage(node, viewport, decode, pages.retry) { actions -> pages.open(node, actions) }
    }
}

internal val LocalAttachmentRendering = compositionLocalOf<AttachmentRendering?> { null }

@Composable
internal fun rememberPreviewImages(
    native: CoreGateway?,
    owner: PreviewOwner,
    objectRevision: String?
): PreviewPages? {
    var pages by remember(native, owner) { mutableStateOf<PreviewPages?>(null) }
    val canPrepare = native != null && owner.profileId != null && owner.noteId != null && owner.generation != null
    val refresh = pages?.needsRefresh(objectRevision) != false
    val retry: () -> Unit = remember(native, owner) { { pages = null } }
    LaunchedEffect(native, owner, objectRevision, refresh) {
        if (!refresh || pages?.opened != null) return@LaunchedEffect
        val gateway = native ?: return@LaunchedEffect
        val profile = owner.profileId ?: return@LaunchedEffect
        val note = owner.noteId ?: return@LaunchedEffect
        val saved = owner.generation ?: return@LaunchedEffect
        pages = null
        try {
            pages = PreviewPages(gateway.previewImages(profile, note, saved), objectRevision, retry = retry)
        } catch (error: CancellationException) {
            throw error
        } catch (_: Exception) {
            pages = PreviewPages(emptyList(), objectRevision, retry = retry)
        }
    }
    val current = pages
    DisposableEffect(current) {
        onDispose { current?.nodes?.forEach { it.`object`?.destroy() } }
    }
    return current ?: remember(native, owner, canPrepare) {
        val hint = if (native == null || (!canPrepare && owner.noteId != null)) {
            R.string.image_cannot_open
        } else {
            R.string.image_wait_local
        }
        PreviewPages(emptyList(), objectRevision, hint)
    }
}

internal fun Modifier.attachmentViewport(viewport: AttachmentViewport): Modifier = onGloballyPositioned {
    viewport.visibleBounds = it.boundsInWindow()
}

@OptIn(androidx.compose.foundation.ExperimentalFoundationApi::class)
@Composable
private fun PreviewImage(
    node: LocalPreviewNode,
    viewport: AttachmentViewport,
    decode: suspend (LocalPreviewObject) -> Bitmap?,
    retry: (() -> Unit)?,
    modifier: Modifier = Modifier.fillMaxSize(),
    onOpen: (Boolean) -> Unit
) {
    var position by remember { mutableStateOf(Rect.Zero) }
    // Layout callbacks update the unscrolled position; scrolling invalidates visibility
    // without reparsing Markdown or checking bitmap buffers on the UI thread.
    val visible by remember(viewport) {
        derivedStateOf {
            val current = position.translate(0f, -viewport.scrollY)
            !current.isEmpty && !viewport.visibleBounds.isEmpty && current.overlaps(viewport.visibleBounds)
        }
    }
    var bitmap by remember(node) { mutableStateOf<Bitmap?>(null) }
    var failed by remember(node) { mutableStateOf(false) }
    val grant = node.`object`
    LaunchedEffect(node, visible) {
        if (visible && grant != null) {
            var reserved = 0
            try {
                // Reserve under the same lock as decoding. Two waiting readers must never each
                // hold a partial reservation. Leaving the viewport releases even a partial claim.
                bitmap = viewport.decodeLock.withLock {
                    val decoded = decode(grant)
                    if (decoded != null) {
                        repeat(previewUnits(decoded.allocationByteCount)) {
                            viewport.decodedSlots.acquire()
                            reserved++
                        }
                    }
                    decoded
                }
                failed = bitmap == null
                if (bitmap != null) awaitCancellation()
            } catch (error: CancellationException) {
                throw error
            } catch (_: Exception) {
                failed = true
            } finally {
                bitmap = null
                repeat(reserved) { viewport.decodedSlots.release() }
            }
        }
    }
    Box(
        modifier.onGloballyPositioned {
            val origin = it.positionInWindow()
            val top = origin.y + viewport.scrollY
            position = Rect(origin.x, top, origin.x + it.size.width, top + it.size.height)
        },
        contentAlignment = Alignment.Center
    ) {
        val label = node.alt.ifBlank { stringResource(R.string.attachment_image) }
        val value = bitmap
        if (value == null) {
            if ((grant == null || failed) && retry != null) {
                val action = stringResource(R.string.search_retry)
                Text(
                    stringResource(R.string.image_unavailable, label) + " · " + action,
                    Modifier.clickable(onClickLabel = action, onClick = retry)
                )
            } else {
                Text(stringResource(R.string.image_wait_local))
            }
        } else {
            Image(
                value.asImageBitmap(),
                contentDescription = label,
                Modifier.fillMaxSize().combinedClickable(
                    onClick = { onOpen(false) },
                    onLongClick = { onOpen(true) }
                )
            )
        }
    }
}
