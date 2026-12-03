package app.djhx.memo

import android.graphics.Bitmap
import androidx.compose.foundation.Image
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.clickable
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
import kotlinx.coroutines.sync.withPermit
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

internal class AttachmentViewport(private val scroll: ScrollState) {
    var visibleBounds by mutableStateOf(Rect.Zero)
    val scrollY: Float get() = scroll.value.toFloat()
    val decodedSlots = Semaphore(4)
    val decodeLock = Mutex()
}

internal class AttachmentRendering(
    val source: String,
    nodes: List<LocalPreviewNode>,
    val viewport: AttachmentViewport,
    val decode: suspend (LocalPreviewObject) -> Bitmap?
) {
    var opened by mutableStateOf<LocalPreviewNode?>(null)
    private val ranges = nodes.groupBy { it.start.toInt() to it.end.toInt() }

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
        PreviewImage(node, viewport, decode, layout) { opened = node }
    }

    fun inline(node: LocalPreviewNode): InlineTextContent = InlineTextContent(
        Placeholder(7.em, 5.em, PlaceholderVerticalAlign.TextCenter)
    ) { PreviewImage(node, viewport, decode) { opened = node } }
}

internal val LocalAttachmentRendering = compositionLocalOf<AttachmentRendering?> { null }

@Composable
internal fun rememberPreviewImages(
    native: CoreGateway?,
    profileId: String?,
    id: String?,
    generation: String?,
    objectRevision: String?
): List<LocalPreviewNode> {
    var images by remember(native, profileId, id, generation, objectRevision) {
        mutableStateOf(emptyList<LocalPreviewNode>())
    }
    LaunchedEffect(native, profileId, id, generation, objectRevision) {
        val gateway = native ?: return@LaunchedEffect
        val profile = profileId ?: return@LaunchedEffect
        val note = id ?: return@LaunchedEffect
        val saved = generation ?: return@LaunchedEffect
        try {
            images = gateway.previewImages(profile, note, saved)
        } catch (error: CancellationException) {
            throw error
        } catch (_: Exception) {
            // Stale or invalid snapshots cannot grant image access.
        }
    }
    val current = images
    DisposableEffect(current) {
        onDispose { current.forEach { it.`object`?.destroy() } }
    }
    return current
}

internal fun Modifier.attachmentViewport(viewport: AttachmentViewport): Modifier = onGloballyPositioned {
    viewport.visibleBounds = it.boundsInWindow()
}

@Composable
private fun PreviewImage(
    node: LocalPreviewNode,
    viewport: AttachmentViewport,
    decode: suspend (LocalPreviewObject) -> Bitmap?,
    modifier: Modifier = Modifier.fillMaxSize(),
    onOpen: () -> Unit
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
    val grant = node.`object`
    LaunchedEffect(node, visible) {
        if (visible && grant != null) {
            viewport.decodedSlots.withPermit {
                try {
                    bitmap = viewport.decodeLock.withLock { decode(grant) }
                    if (bitmap != null) awaitCancellation()
                } catch (error: CancellationException) {
                    throw error
                } catch (_: Exception) {
                    // Failed authorization or local I/O remains an inert placeholder.
                } finally {
                    bitmap = null
                }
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
            Text(stringResource(R.string.image_unavailable, label))
        } else {
            Image(value.asImageBitmap(), contentDescription = label, Modifier.fillMaxSize().clickable(onClick = onOpen))
        }
    }
}
