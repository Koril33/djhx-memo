package app.djhx.memo

import android.graphics.Bitmap
import android.graphics.ImageDecoder
import android.util.Size
import androidx.camera.core.CameraSelector
import androidx.camera.core.CameraState
import androidx.camera.core.ImageCapture
import androidx.camera.core.ImageCaptureException
import androidx.camera.core.Preview
import androidx.camera.core.resolutionselector.ResolutionSelector
import androidx.camera.core.resolutionselector.ResolutionStrategy
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.lifecycle.awaitInstance
import androidx.camera.view.PreviewView
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.lifecycle.Observer
import androidx.lifecycle.compose.LocalLifecycleOwner
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.asExecutor
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File
import java.nio.ByteBuffer
import java.util.concurrent.Executor
import kotlin.coroutines.resume
import kotlin.coroutines.resumeWithException
import kotlin.coroutines.suspendCoroutine

@Composable
internal fun PhotoDialog(
    edit: ImageEdit,
    waitMessage: Int?,
    onBack: () -> Unit,
    onConfirm: (ImageSource.Capture) -> Unit
) {
    val context = LocalContext.current
    val configuration = LocalConfiguration.current
    var front by rememberSaveable { mutableStateOf(false) }
    val back = { if (edit.shot != null) edit.shot = null else onBack() }
    // On API 35 a floating dialog can measure the entire display while its window is
    // clipped to the system bars. Measure the available area in the activity instead.
    val insets = WindowInsets.systemBars.union(WindowInsets.displayCutout)
    BoxWithConstraints(Modifier.fillMaxSize().windowInsetsPadding(insets)) {
        val frame = Modifier.size(maxWidth, maxHeight).background(Color.Black)
        Dialog(onDismissRequest = back, properties = DialogProperties(usePlatformDefaultWidth = false)) {
            CompositionLocalProvider(
                LocalContext provides context,
                LocalConfiguration provides configuration,
                LocalContentColor provides Color.White
            ) {
                Column(frame) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        MemoIconButton(R.drawable.ic_ui_arrow_left, stringResource(R.string.back), onClick = back)
                        Text(stringResource(R.string.image_camera), style = MaterialTheme.typography.titleMedium)
                    }
                    val photo = edit.shot
                    if (photo == null) {
                        LiveCamera(front = front, onSwitch = { front = !front }) { edit.shot = it }
                    } else {
                        PhotoReview(photo, waitMessage, back) { onConfirm(photo) }
                    }
                }
            }
        }
    }
}

@Composable
private fun ColumnScope.PhotoReview(
    photo: ImageSource.Capture,
    waitMessage: Int?,
    retake: () -> Unit,
    confirm: () -> Unit
) {
    var bitmap by remember(photo) { mutableStateOf<Bitmap?>(null) }
    var failed by remember(photo) { mutableStateOf(false) }
    LaunchedEffect(photo) {
        runMemoOperation {
            withContext(Dispatchers.Default) {
                // ImageDecoder applies the JPEG orientation. Only a sampled copy is shown for review.
                ImageDecoder.decodeBitmap(ImageDecoder.createSource(ByteBuffer.wrap(photo.jpeg))) { decoder, info, _ ->
                    decoder.setTargetSampleSize((maxOf(info.size.width, info.size.height) + 1279) / 1280)
                }
            }
        }.onSuccess { bitmap = it }.onFailure { failed = true }
    }
    Box(Modifier.weight(1f).fillMaxWidth(), contentAlignment = Alignment.Center) {
        val preview = bitmap
        when {
            preview != null -> Image(
                preview.asImageBitmap(),
                stringResource(R.string.image_camera),
                Modifier.fillMaxSize()
            )
            failed -> Text(stringResource(R.string.camera_failed))
            else -> CircularProgressIndicator()
        }
    }
    if (waitMessage != null) {
        Text(
            stringResource(waitMessage),
            Modifier.padding(horizontal = 16.dp),
            style = MaterialTheme.typography.bodyMedium
        )
    }
    Row(
        Modifier.fillMaxWidth().padding(vertical = 16.dp),
        horizontalArrangement = Arrangement.SpaceEvenly,
        verticalAlignment = Alignment.CenterVertically
    ) {
        TextButton(onClick = retake) { Text(stringResource(R.string.camera_retake), color = Color.White) }
        Button(onClick = confirm, enabled = bitmap != null && waitMessage == null) {
            Text(stringResource(R.string.camera_use))
        }
    }
}

private data class Lens(val capture: ImageCapture, val hasFlash: Boolean, val canSwitch: Boolean)

/** The tile and expanded camera own separate bindings. Leaving either releases only its own use cases. */
@Composable
internal fun LiveCamera(
    front: Boolean = false,
    onSwitch: () -> Unit = {},
    onShot: ((ImageSource.Capture) -> Unit)? = null
) {
    val expanded = onShot != null
    val context = LocalContext.current
    val owner = LocalLifecycleOwner.current
    val scope = rememberCoroutineScope()
    var lens by remember { mutableStateOf<Lens?>(null) }
    var failed by remember { mutableStateOf(false) }
    var shooting by remember { mutableStateOf(false) }
    var captureFailed by remember { mutableStateOf(false) }
    val view = remember(context, front) {
        PreviewView(context).apply {
            // TextureView follows the clipped sheet during its slide and size changes.
            implementationMode = PreviewView.ImplementationMode.COMPATIBLE
            scaleType = if (expanded) PreviewView.ScaleType.FIT_CENTER else PreviewView.ScaleType.FILL_CENTER
        }
    }
    LaunchedEffect(view, owner) {
        lens = null
        failed = false
        runMemoOperation {
            val provider = ProcessCameraProvider.awaitInstance(context)
            val rear = provider.hasCamera(CameraSelector.DEFAULT_BACK_CAMERA)
            val selfie = provider.hasCamera(CameraSelector.DEFAULT_FRONT_CAMERA)
            check(rear || selfie)
            val selector = if (!rear || (front && selfie)) CameraSelector.DEFAULT_FRONT_CAMERA else CameraSelector.DEFAULT_BACK_CAMERA
            val preview = Preview.Builder().build().also { it.surfaceProvider = view.surfaceProvider }
            val capture = photoCapture()
            val camera = if (expanded) {
                provider.bindToLifecycle(owner, selector, preview, capture)
            } else {
                provider.bindToLifecycle(owner, selector, preview)
            }
            val controls = Lens(capture, camera.cameraInfo.hasFlashUnit(), rear && selfie)
            val state = camera.cameraInfo.cameraState
            val errors = Observer<CameraState> { failed = it.error != null }
            val stream = Observer<PreviewView.StreamState> {
                lens = if (it == PreviewView.StreamState.STREAMING) controls else null
            }
            try {
                state.observe(owner, errors)
                view.previewStreamState.observe(owner, stream)
                awaitCancellation()
            } finally {
                state.removeObserver(errors)
                view.previewStreamState.removeObserver(stream)
                provider.unbind(preview, capture)
            }
        }.onFailure { failed = true }
    }
    Column(Modifier.fillMaxSize()) {
        Box(Modifier.fillMaxWidth().weight(1f).background(Color.Black), contentAlignment = Alignment.Center) {
            key(view) { AndroidView(factory = { view }, modifier = Modifier.fillMaxSize()) }
            if (failed || captureFailed) {
                Text(
                    stringResource(if (failed) R.string.camera_unavailable else R.string.camera_failed),
                    Modifier.background(Color.Black.copy(alpha = 0.7f)).padding(12.dp),
                    color = Color.White
                )
            } else if (lens == null || shooting) {
                CircularProgressIndicator(color = Color.White)
            }
        }
        if (onShot != null) {
            CameraControls(
                lens,
                enabled = !shooting && !failed,
                switch = {
                    lens = null
                    captureFailed = false
                    onSwitch()
                },
                shoot = { capture ->
                    shooting = true
                    captureFailed = false
                    scope.launch {
                        runMemoOperation {
                            capture.targetRotation = view.display.rotation
                            capture.jpeg(context.cacheDir, context.mainExecutor)
                        }
                            .onSuccess(onShot).onFailure { captureFailed = true }
                        shooting = false
                    }
                }
            )
        }
    }
}

@Composable
private fun CameraControls(lens: Lens?, enabled: Boolean, switch: () -> Unit, shoot: (ImageCapture) -> Unit) {
    var flash by remember(lens) { mutableStateOf(false) }
    val shutter = stringResource(R.string.camera_shutter)
    Row(
        Modifier.fillMaxWidth().padding(vertical = 12.dp),
        horizontalArrangement = Arrangement.SpaceEvenly,
        verticalAlignment = Alignment.CenterVertically
    ) {
        Box(Modifier.size(48.dp)) {
            if (lens?.hasFlash == true) {
                MemoIconButton(
                    if (flash) R.drawable.ic_ui_zap else R.drawable.ic_ui_zap_off,
                    stringResource(if (flash) R.string.camera_flash_disable else R.string.camera_flash_enable),
                    enabled
                ) { flash = !flash }
            }
        }
        IconButton(
            onClick = {
                if (lens != null) {
                    lens.capture.flashMode = if (flash && lens.hasFlash) ImageCapture.FLASH_MODE_ON else ImageCapture.FLASH_MODE_OFF
                    shoot(lens.capture)
                }
            },
            enabled = enabled && lens != null,
            modifier = Modifier.size(
                72.dp
            ).border(2.dp, Color.White, CircleShape).semantics { contentDescription = shutter }
        ) {
            Box(Modifier.size(58.dp).background(if (enabled && lens != null) Color.White else Color.Gray, CircleShape))
        }
        Box(Modifier.size(48.dp)) {
            if (lens?.canSwitch == true) {
                MemoIconButton(
                    R.drawable.ic_ui_switch_camera,
                    stringResource(R.string.camera_switch),
                    enabled,
                    onClick = switch
                )
            }
        }
    }
}

private fun photoCapture(): ImageCapture {
    // Bound the encoded source before allocating it. The normal core pipeline still validates and sanitizes it.
    val strategy = ResolutionStrategy(Size(2048, 1536), ResolutionStrategy.FALLBACK_RULE_CLOSEST_LOWER)
    val resolution = ResolutionSelector.Builder().setResolutionStrategy(strategy).build()
    return ImageCapture.Builder().setResolutionSelector(resolution).setIoExecutor(photoIo.asExecutor()).build()
}

private suspend fun ImageCapture.jpeg(cache: File, executor: Executor) = stagedPhoto(cache) { target ->
    val options = ImageCapture.OutputFileOptions.Builder(target).build()
    withContext(Dispatchers.Main.immediate) {
        // A canceled preview must not delete the directory underneath CameraX's JPEG/EXIF writer.
        suspendCoroutine<Unit> { continuation ->
            takePicture(
                options,
                executor,
                object : ImageCapture.OnImageSavedCallback {
                    override fun onImageSaved(result: ImageCapture.OutputFileResults) = continuation.resume(Unit)
                    override fun onError(exception: ImageCaptureException) = continuation.resumeWithException(exception)
                }
            )
        }
    }
}
