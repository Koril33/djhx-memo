package app.djhx.memo

import android.graphics.Bitmap
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.gestures.*
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.geometry.center
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.toSize
import kotlin.math.abs
import kotlin.math.roundToInt

internal data class ViewerImage(val bitmap: Bitmap, val mime: String, val bytes: Int)

private val scales = listOf(.1f, .25f, .5f, .75f, 1f, 1.25f, 1.5f, 2f, 3f, 4f, 6f, 8f)

internal fun fitScale(view: Size, image: Size): Float =
    if (view.isEmpty() || image.isEmpty()) 1f else minOf(view.width / image.width, view.height / image.height, 1f)

/** Scale relative to fit; offsets in viewport pixels. The absolute zoom limit
 * must still allow 100% on very tall screenshots with an unusually small fit. */
internal data class ImageTransform(val scale: Float = 1f, val offset: Offset = Offset.Zero) {
    fun gesture(view: Size, image: Size, focus: Offset, pan: Offset, zoom: Float): ImageTransform {
        if (view.isEmpty() || image.isEmpty()) return this
        val fit = fitScale(view, image)
        val factor = (scale * zoom).coerceIn(minOf(.1f / fit, 1f), 8f / fit)
        if (abs(factor - 1f) < .0001f) return ImageTransform()
        val maxX = ((image.width * fit * factor - view.width) / 2).coerceAtLeast(0f)
        val maxY = ((image.height * fit * factor - view.height) / 2).coerceAtLeast(0f)
        val pivot = focus - view.center
        val moved = pivot + (offset - pivot) * (factor / scale) + pan
        return ImageTransform(factor, Offset(moved.x.coerceIn(-maxX, maxX), moved.y.coerceIn(-maxY, maxY)))
    }
}

internal class ViewerZoom(val image: Size) {
    var view by mutableStateOf(Size.Zero)
        private set
    var transform by mutableStateOf(ImageTransform())
        private set
    val fit get() = fitScale(view, image)
    val fitted get() = transform.scale == 1f
    val actual get() = fit * transform.scale
    val percent get() = (actual * 100).roundToInt()
    val canEnlarge get() = actual < 7.9999f
    val canReduce get() = actual > minOf(.1f, fit) + .0001f

    fun resize(next: Size) {
        val previous = actual
        view = next
        if (!fitted) setScale(previous)
    }

    fun step(increase: Boolean) {
        val levels = (scales + fit).sorted()
        val target = if (increase) levels.firstOrNull { it > actual + .0001f } else levels.lastOrNull { it < actual - .0001f }
        if (target != null) setScale(target)
    }

    fun setScale(target: Float, pivot: Offset = view.center) = gesture(pivot, Offset.Zero, target / actual)

    fun doubleTap(pivot: Offset) {
        if (!fitted) transform = ImageTransform() else setScale(if (fit == 1f) 2f else 1f, pivot)
    }

    fun gesture(pivot: Offset, pan: Offset, zoom: Float) {
        transform = transform.gesture(view, image, pivot, pan, zoom)
    }
}

@Composable
internal fun ViewerCanvas(
    bitmap: Bitmap?,
    label: String,
    zoom: ViewerZoom,
    toggle: () -> Unit,
    page: (Int) -> Unit
) {
    val onPage by rememberUpdatedState(page)
    val onToggle by rememberUpdatedState(toggle)
    val image = remember(bitmap) { bitmap?.asImageBitmap() }
    val checker = Color.Gray.copy(alpha = .1f)
    Canvas(
        Modifier.fillMaxSize().clipToBounds()
            .semantics { contentDescription = label }
            .onSizeChanged { zoom.resize(it.toSize()) }
            .pointerInput(zoom) {
                detectTapGestures(onDoubleTap = zoom::doubleTap, onTap = { onToggle() })
            }
            .pointerInput(zoom) {
                val threshold = 56.dp.toPx()
                val edge = 24.dp.toPx()
                awaitEachGesture {
                    val start = awaitFirstDown(requireUnconsumed = false)
                    var slide = zoom.fitted && start.position.x in edge..(size.width - edge)
                    var movement = Offset.Zero
                    var transforming = false
                    do {
                        val event = awaitPointerEvent()
                        if (event.changes.size > 1) {
                            slide = false
                            transforming = true
                        }
                        val delta = event.calculatePan()
                        movement += delta
                        if (movement.getDistance() > viewConfiguration.touchSlop) transforming = true
                        if (transforming && event.changes.any { it.pressed && it.previousPressed }) {
                            if (!slide) {
                                zoom.gesture(
                                    event.calculateCentroid(useCurrent = false),
                                    delta,
                                    event.calculateZoom()
                                )
                            }
                            event.changes.forEach { it.consume() }
                        }
                    } while (event.changes.any { it.pressed })
                    if (slide && abs(movement.x) > threshold && abs(movement.x) > abs(movement.y) * 1.5f) {
                        onPage(if (movement.x < 0) 1 else -1)
                    }
                }
            }
    ) {
        if (image == null || bitmap == null) return@Canvas
        val extent = zoom.image * zoom.actual
        val top = center + zoom.transform.offset - extent.center
        if (bitmap.hasAlpha()) {
            val tile = 10.dp.toPx()
            clipRect(top.x, top.y, top.x + extent.width, top.y + extent.height) {
                for (y in 0..(size.height / tile).toInt()) {
                    for (x in y % 2..(size.width / tile).toInt() step 2) {
                        drawRect(checker, Offset(x * tile, y * tile), Size(tile, tile))
                    }
                }
            }
        }
        drawImage(
            image,
            dstOffset = IntOffset(top.x.roundToInt(), top.y.roundToInt()),
            dstSize = IntSize(extent.width.roundToInt().coerceAtLeast(1), extent.height.roundToInt().coerceAtLeast(1))
        )
    }
}
