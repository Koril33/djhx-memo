package app.djhx.memo

import android.graphics.Bitmap
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Image
import androidx.compose.foundation.gestures.detectTransformGestures
import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.toSize
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import uniffi.djhx_memo_core.LocalPreviewObject

internal data class ViewerImage(val bitmap: Bitmap, val mime: String)

/** Offsets are in viewport pixels relative to the fitted image centre. */
internal data class ImageTransform(val scale: Float = 1f, val offset: Offset = Offset.Zero) {
    fun gesture(view: Size, image: Size, focus: Offset, pan: Offset, zoom: Float): ImageTransform {
        if (view.isEmpty() || image.isEmpty()) return this
        val next = (scale * zoom).coerceIn(1f, 8f)
        val fit = minOf(view.width / image.width, view.height / image.height)
        val maxX = ((image.width * fit * next - view.width) / 2).coerceAtLeast(0f)
        val maxY = ((image.height * fit * next - view.height) / 2).coerceAtLeast(0f)
        val pivot = focus - Offset(view.width / 2, view.height / 2)
        val moved = pivot + (offset - pivot) * (next / scale) + pan
        return ImageTransform(next, Offset(moved.x.coerceIn(-maxX, maxX), moved.y.coerceIn(-maxY, maxY)))
    }
}

@Composable
internal fun ImageViewer(grant: LocalPreviewObject, alt: String, gateway: CoreGateway, close: () -> Unit) {
    var image by remember { mutableStateOf<ViewerImage?>(null) }
    var failed by remember { mutableStateOf(false) }
    LaunchedEffect(grant) {
        try {
            image = gateway.loadViewerImage(grant)
        } catch (cancel: CancellationException) {
            throw cancel
        } catch (_: Exception) {
            failed = true
        }
    }
    Dialog(onDismissRequest = close, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Surface(Modifier.fillMaxSize()) {
            Column(Modifier.safeDrawingPadding()) {
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                    TextButton(onClick = close) { Text(stringResource(R.string.close)) }
                    image?.let { ImageSaveButton(it.mime, grant, gateway) }
                }
                val label = alt.ifBlank { stringResource(R.string.attachment_image) }
                Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                    val loaded = image
                    if (loaded != null) {
                        ZoomImage(loaded.bitmap, label)
                    } else if (failed) {
                        Text(stringResource(R.string.image_unavailable, label))
                    } else {
                        CircularProgressIndicator()
                    }
                }
            }
        }
    }
}

@Composable
private fun ZoomImage(bitmap: Bitmap, label: String) {
    var transform by remember(bitmap) { mutableStateOf(ImageTransform()) }
    val dimensions = Size(bitmap.width.toFloat(), bitmap.height.toFloat())
    Box(
        Modifier.fillMaxSize().clipToBounds().pointerInput(bitmap) {
            detectTransformGestures { centroid, pan, zoom, _ ->
                transform = transform.gesture(size.toSize(), dimensions, centroid, pan, zoom)
            }
        }
    ) {
        Image(
            bitmap.asImageBitmap(),
            label,
            Modifier.fillMaxSize().graphicsLayer {
                scaleX = transform.scale
                scaleY = transform.scale
                translationX = transform.offset.x
                translationY = transform.offset.y
            },
            contentScale = ContentScale.Fit
        )
    }
}

@Composable
private fun ImageSaveButton(mime: String, grant: LocalPreviewObject, gateway: CoreGateway) {
    val scope = rememberCoroutineScope()
    var pending by remember { mutableStateOf(false) }
    var message by remember { mutableIntStateOf(0) }
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument(mime)) { uri ->
        if (uri == null || !pending) {
            pending = false
        } else {
            scope.launch {
                try {
                    gateway.saveViewerImage(grant, mime, uri)
                    message = R.string.viewer_saved
                } catch (cancel: CancellationException) {
                    throw cancel
                } catch (_: Exception) {
                    message = R.string.viewer_save_failed
                } finally {
                    pending = false
                }
            }
        }
    }
    Column(horizontalAlignment = Alignment.End) {
        TextButton(enabled = !pending, onClick = {
            message = 0
            pending = true
            try {
                picker.launch(if (mime == "image/png") "image.png" else "image.jpg")
            } catch (_: android.content.ActivityNotFoundException) {
                message = R.string.export_missing
                pending = false
            } catch (_: SecurityException) {
                message = R.string.export_permission
                pending = false
            }
        }) { Text(stringResource(R.string.viewer_save_as)) }
        if (message != 0) Text(stringResource(message), Modifier.padding(horizontal = 8.dp))
    }
}
