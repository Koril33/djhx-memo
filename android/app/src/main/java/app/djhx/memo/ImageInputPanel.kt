package app.djhx.memo

import android.Manifest
import android.content.pm.PackageManager
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect

/** Launchers live as long as the pending edit, including while a system picker covers the activity. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun ImageInputPanel(model: MemoModel, edit: ImageEdit) {
    val context = LocalContext.current
    val configuration = LocalConfiguration.current
    fun cameraGranted() = context.checkSelfPermission(Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED
    var allowed by remember { mutableStateOf(cameraGranted()) }
    var expanded by rememberSaveable { mutableStateOf(false) }
    var external by rememberSaveable { mutableStateOf(false) }
    var message by rememberSaveable { mutableIntStateOf(0) }
    val dismiss = { model.finishImage(edit.token, null) }
    val finish: (Result<ImageSource.Picked?>) -> Unit = { result ->
        if (model.imageEdit === edit) {
            model.finishImage(edit.token, result.getOrNull())
            result.exceptionOrNull()?.let(model::report)
        }
    }
    val gallery = rememberLauncherForActivityResult(
        remember { ImagePickerContract(ActivityResultContracts.PickMultipleVisualMedia(MAX_PICKED_IMAGES)) },
        finish
    )
    val files = rememberLauncherForActivityResult(
        remember { ImagePickerContract(ActivityResultContracts.OpenMultipleDocuments()) },
        finish
    )
    val permission = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        allowed = granted
        expanded = granted
        message = if (granted) 0 else R.string.camera_permission
    }
    LifecycleEventEffect(Lifecycle.Event.ON_RESUME) {
        allowed = cameraGranted()
        if (allowed && message == R.string.camera_permission) message = 0
    }
    fun openPicker(launch: () -> Unit) {
        if (external) return
        external = true
        runMemoOperation(launch).onFailure {
            external = false
            message = R.string.image_read_failed
        }
    }
    if (external) return
    if (edit.shot != null || (expanded && allowed)) {
        PhotoDialog(edit, model.cameraWaitMessage, onBack = { expanded = false }) { photo ->
            model.finishImage(edit.token, photo)
        }
        return
    }
    ModalBottomSheet(
        onDismissRequest = dismiss,
        sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    ) {
        CompositionLocalProvider(LocalContext provides context, LocalConfiguration provides configuration) {
            Column(Modifier.verticalScroll(rememberScrollState()).padding(start = 20.dp, end = 20.dp, bottom = 24.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(
                        stringResource(R.string.insert_image),
                        Modifier.weight(1f),
                        style = MaterialTheme.typography.titleLarge
                    )
                    MemoIconButton(R.drawable.ic_ui_x, stringResource(R.string.close), onClick = dismiss)
                }
                Spacer(Modifier.height(12.dp))
                Row(Modifier.fillMaxWidth().height(176.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    CameraTile(allowed, Modifier.weight(1f)) {
                        if (allowed) {
                            expanded = true
                        } else {
                            permission.launch(Manifest.permission.CAMERA)
                        }
                    }
                    Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                        PickerTile(R.drawable.ic_ui_image, R.string.image_gallery, Modifier.weight(1f)) {
                            openPicker {
                                val images = ActivityResultContracts.PickVisualMedia.ImageOnly
                                gallery.launch(PickVisualMediaRequest(images))
                            }
                        }
                        PickerTile(R.drawable.ic_ui_file_input, R.string.image_files, Modifier.weight(1f)) {
                            openPicker { files.launch(arrayOf("image/jpeg", "image/png")) }
                        }
                    }
                }
                Text(
                    stringResource(R.string.image_pick_hint, MAX_PICKED_IMAGES),
                    Modifier.padding(top = 12.dp),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant
                )
                if (message != 0) {
                    Text(
                        stringResource(message),
                        Modifier.padding(top = 16.dp),
                        color = MaterialTheme.colorScheme.error
                    )
                }
            }
        }
    }
}

@Composable
private fun PickerTile(icon: Int, title: Int, modifier: Modifier, onClick: () -> Unit) {
    Surface(
        onClick = onClick,
        modifier = modifier.fillMaxWidth(),
        shape = RoundedCornerShape(18.dp),
        color = MaterialTheme.colorScheme.surfaceContainerHigh
    ) {
        Row(Modifier.padding(horizontal = 16.dp), verticalAlignment = Alignment.CenterVertically) {
            MemoIcon(icon, tint = MaterialTheme.colorScheme.primary)
            Spacer(Modifier.width(12.dp))
            Text(stringResource(title), style = MaterialTheme.typography.titleMedium)
        }
    }
}

@Composable
private fun CameraTile(allowed: Boolean, modifier: Modifier, onClick: () -> Unit) {
    val colors = MaterialTheme.colorScheme
    Box(
        modifier.fillMaxHeight().clip(RoundedCornerShape(18.dp)).background(colors.primary)
            .clickable(role = Role.Button, onClick = onClick),
        contentAlignment = Alignment.Center
    ) {
        if (allowed) LiveCamera()
        Column(
            Modifier.align(if (allowed) Alignment.BottomCenter else Alignment.Center)
                .fillMaxWidth().background(if (allowed) Color.Black.copy(alpha = 0.55f) else Color.Transparent)
                .padding(vertical = 8.dp),
            horizontalAlignment = Alignment.CenterHorizontally
        ) {
            val foreground = if (allowed) Color.White else colors.onPrimary
            MemoIcon(R.drawable.ic_ui_camera, tint = foreground)
            Text(
                stringResource(R.string.image_camera),
                color = foreground,
                style = MaterialTheme.typography.titleMedium
            )
        }
    }
}
