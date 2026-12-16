package app.djhx.memo

import android.os.Build
import android.view.KeyEvent
import android.view.accessibility.AccessibilityManager
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.focusable
import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.geometry.center
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.DialogProperties
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import uniffi.djhx_memo_core.LocalPreviewNode

@Composable
internal fun ImageViewer(
    nodes: List<LocalPreviewNode>,
    initial: Int,
    gateway: CoreGateway,
    actions: Boolean,
    close: () -> Unit
) {
    if (initial !in nodes.indices) return
    var index by remember { mutableIntStateOf(initial) }
    var menu by remember { mutableStateOf(actions) }
    var pending by remember { mutableStateOf(false) }
    val dismiss = { if (!pending) close() }
    val page: (Int) -> Unit = { step ->
        if (!pending && index + step in nodes.indices) {
            menu = false
            index += step
        }
    }
    // A floating dialog can measure the full display but clip its bottom controls at
    // the system bars. Let ViewerPage apply safeDrawingPadding to the full window once.
    LocalizedDialog(
        onDismissRequest = dismiss,
        properties = DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false)
    ) {
        // A position owns the decoded bitmap, grant, transform, output callback
        // and information sheet. Switching cancels the previous request scope.
        key(index) {
            ViewerPage(
                nodes[index], gateway, index, nodes.size, menu, pending,
                { menu = false }, { pending = it }, page, dismiss
            )
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun ViewerPage(
    node: LocalPreviewNode,
    gateway: CoreGateway,
    index: Int,
    count: Int,
    menu: Boolean,
    pending: Boolean,
    closeMenu: () -> Unit,
    setPending: (Boolean) -> Unit,
    page: (Int) -> Unit,
    close: () -> Unit
) {
    val grant = node.`object`
    var attempt by remember { mutableIntStateOf(0) }
    var image by remember { mutableStateOf<ViewerImage?>(null) }
    var failed by remember { mutableStateOf(false) }
    var info by remember { mutableStateOf(false) }
    var controls by remember { mutableStateOf(true) }
    var message by remember { mutableIntStateOf(0) }
    val focus = remember { FocusRequester() }
    val label = node.alt.ifBlank { stringResource(R.string.attachment_image) }
    LaunchedEffect(attempt) {
        failed = false
        try {
            image = gateway.loadViewerImage(checkNotNull(grant))
        } catch (cancel: CancellationException) {
            throw cancel
        } catch (_: Exception) {
            failed = true
        }
    }
    LaunchedEffect(message) {
        if (message != 0) {
            delay(3500)
            message = 0
        }
    }
    val loaded = image
    val density = LocalDensity.current.density
    val zoom = remember(loaded, density) {
        ViewerZoom(loaded?.bitmap?.let { Size(it.width * density, it.height * density) } ?: Size.Zero)
    }
    val (save, copy) = rememberViewerActions(
        grant,
        gateway,
        loaded?.mime ?: "image/png",
        closeMenu,
        setPending
    ) { message = it }
    val showInfo = {
        closeMenu()
        info = true
    }
    val ready = loaded != null && !pending
    val back = { if (info) info = false else if (menu) closeMenu() else close() }
    LaunchedEffect(Unit) { focus.requestFocus() }
    Surface(
        Modifier.fillMaxSize().onPreviewKeyEvent {
            val event = it.nativeKeyEvent
            !pending && event.action == KeyEvent.ACTION_DOWN && viewerKey(event, zoom, page, back, copy.takeIf { ready })
        }.focusRequester(focus).focusable()
    ) {
        Column(Modifier.safeDrawingPadding()) {
            Box(Modifier.fillMaxWidth().height(48.dp)) {
                if (controls) {
                    ViewerToolbar(label, loaded != null, pending, close, copy, save, showInfo)
                }
            }
            Box(Modifier.weight(1f).fillMaxWidth(), contentAlignment = Alignment.Center) {
                ViewerContent(loaded, zoom, label, failed, message, page, { controls = !controls }, { attempt++ })
            }
            if (count > 1) {
                Box(Modifier.fillMaxWidth().height(48.dp), contentAlignment = Alignment.Center) {
                    if (controls) ViewerPaging(index, count, !pending, page)
                }
            }
            Box(Modifier.fillMaxWidth().height(48.dp), contentAlignment = Alignment.Center) {
                if (controls && loaded != null) ViewerControls(zoom)
            }
        }
    }
    if (info && loaded != null) {
        ModalBottomSheet(onDismissRequest = { info = false }) { ImageDetails(loaded) }
    }
    if (menu) {
        ModalBottomSheet(onDismissRequest = closeMenu) {
            MemoMenuItem(R.drawable.ic_ui_eye, stringResource(R.string.viewer_view), onClick = closeMenu)
            MemoMenuItem(R.drawable.ic_ui_copy, stringResource(R.string.viewer_copy), ready, onClick = copy)
            MemoMenuItem(R.drawable.ic_ui_download, stringResource(R.string.viewer_save_as), ready, onClick = save)
            MemoMenuItem(R.drawable.ic_ui_info, stringResource(R.string.viewer_info), ready, onClick = showInfo)
        }
    }
}

@Composable
private fun BoxScope.ViewerContent(
    loaded: ViewerImage?,
    zoom: ViewerZoom,
    label: String,
    failed: Boolean,
    message: Int,
    page: (Int) -> Unit,
    toggle: () -> Unit,
    retry: () -> Unit
) {
    val context = LocalContext.current
    key(zoom) {
        ViewerCanvas(loaded?.bitmap, label, zoom, {
            if (loaded != null && !context.getSystemService(AccessibilityManager::class.java).isTouchExplorationEnabled) {
                toggle()
            }
        }, page)
    }
    if (failed) {
        Column(horizontalAlignment = Alignment.CenterHorizontally) {
            Text(
                stringResource(R.string.image_unavailable, label),
                maxLines = 2,
                overflow = TextOverflow.Ellipsis
            )
            TextButton(onClick = retry) { Text(stringResource(R.string.viewer_retry)) }
        }
    } else if (loaded == null) {
        CircularProgressIndicator()
    }
    if (message != 0) {
        Snackbar(Modifier.align(Alignment.BottomCenter).padding(8.dp)) { Text(stringResource(message)) }
    }
}

@Composable
private fun ViewerToolbar(
    label: String,
    loaded: Boolean,
    pending: Boolean,
    close: () -> Unit,
    copy: () -> Unit,
    save: () -> Unit,
    showInfo: () -> Unit
) {
    Row(verticalAlignment = Alignment.CenterVertically) {
        MemoIconButton(
            R.drawable.ic_ui_arrow_left,
            stringResource(R.string.close),
            !pending,
            onClick = close
        )
        Text(label, Modifier.weight(1f).clearAndSetSemantics { }, maxLines = 1, overflow = TextOverflow.Ellipsis)
        if (loaded) {
            MemoIconButton(
                R.drawable.ic_ui_copy,
                stringResource(R.string.viewer_copy),
                !pending,
                onClick = copy
            )
            MemoIconButton(
                R.drawable.ic_ui_download,
                stringResource(R.string.viewer_save_as),
                !pending,
                onClick = save
            )
            MemoIconButton(
                R.drawable.ic_ui_info,
                stringResource(R.string.viewer_info),
                !pending,
                onClick = showInfo
            )
        }
    }
}

private data class ViewerActions(val save: () -> Unit, val copy: () -> Unit)

@Composable
private fun rememberViewerActions(
    grant: uniffi.djhx_memo_core.LocalPreviewObject?,
    gateway: CoreGateway,
    mime: String,
    closeMenu: () -> Unit,
    setPending: (Boolean) -> Unit,
    notify: (Int) -> Unit
): ViewerActions {
    val scope = rememberCoroutineScope()
    var sending by remember { mutableStateOf(false) }
    fun begin(): Boolean {
        if (sending || grant == null) return false
        sending = true
        setPending(true)
        closeMenu()
        notify(0)
        return true
    }
    fun finish() {
        sending = false
        setPending(false)
    }

    val picker = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument(mime)) { uri ->
        if (uri == null || !sending || grant == null) {
            finish()
        } else {
            scope.launch {
                try {
                    gateway.saveViewerImage(grant, mime, uri)
                    notify(R.string.viewer_saved)
                } catch (cancel: CancellationException) {
                    throw cancel
                } catch (_: Exception) {
                    notify(R.string.viewer_save_failed)
                } finally {
                    finish()
                }
            }
        }
    }
    val save: () -> Unit = save@{
        if (!begin()) return@save
        try {
            picker.launch(if (mime == "image/png") "image.png" else "image.jpg")
        } catch (_: android.content.ActivityNotFoundException) {
            notify(R.string.export_missing)
            finish()
        } catch (_: SecurityException) {
            notify(R.string.export_permission)
            finish()
        }
    }
    val copy: () -> Unit = copy@{
        if (!begin()) return@copy
        scope.launch {
            try {
                gateway.copyViewerImage(checkNotNull(grant))
                if (Build.VERSION.SDK_INT < 33) notify(R.string.viewer_copied)
            } catch (cancel: CancellationException) {
                throw cancel
            } catch (_: Exception) {
                notify(R.string.viewer_copy_failed)
            } finally {
                finish()
            }
        }
    }
    return ViewerActions(save, copy)
}

@Composable
private fun ViewerPaging(index: Int, count: Int, enabled: Boolean, page: (Int) -> Unit) {
    @Composable
    fun Arrow(previous: Boolean, allowed: Boolean) {
        val label = stringResource(if (previous) R.string.viewer_previous else R.string.viewer_next)
        IconButton(
            onClick = { page(if (previous) -1 else 1) },
            enabled = enabled && allowed,
            modifier = Modifier.size(48.dp).semantics { contentDescription = label }
        ) { MemoIcon(R.drawable.ic_ui_chevron_down, Modifier.rotate(if (previous) 90f else -90f)) }
    }
    Row(verticalAlignment = Alignment.CenterVertically) {
        Arrow(true, index > 0)
        Text("${index + 1} / $count", Modifier.padding(horizontal = 12.dp), style = MaterialTheme.typography.labelLarge)
        Arrow(false, index + 1 < count)
    }
}

@Composable
private fun ViewerControls(zoom: ViewerZoom) {
    val original = stringResource(R.string.viewer_original)
    Row(verticalAlignment = Alignment.CenterVertically) {
        MemoIconButton(
            R.drawable.viewer_minus,
            stringResource(R.string.viewer_zoom_out),
            zoom.canReduce
        ) { zoom.step(false) }
        Box(Modifier.width(58.dp), contentAlignment = Alignment.Center) {
            Text("${zoom.percent}%", style = MaterialTheme.typography.labelLarge)
        }
        MemoIconButton(
            R.drawable.ic_ui_plus,
            stringResource(R.string.viewer_zoom_in),
            zoom.canEnlarge
        ) { zoom.step(true) }
        VerticalDivider(Modifier.height(20.dp).padding(horizontal = 4.dp))
        IconButton(
            onClick = { zoom.setScale(1f) },
            modifier = Modifier.size(48.dp).semantics { contentDescription = original }
        ) {
            Text("1:1")
        }
        MemoIconButton(R.drawable.viewer_fit, stringResource(R.string.viewer_fit)) { zoom.setScale(zoom.fit) }
    }
}

@Composable
private fun ImageDetails(image: ViewerImage) {
    Column(Modifier.fillMaxWidth().padding(horizontal = 24.dp).padding(bottom = 24.dp)) {
        Text(stringResource(R.string.viewer_info), style = MaterialTheme.typography.titleMedium)
        listOf(
            R.string.viewer_dimensions to "${image.bitmap.width} × ${image.bitmap.height} px",
            R.string.viewer_format to if (image.mime == "image/png") "PNG" else "JPEG",
            R.string.viewer_size to stringResource(R.string.viewer_bytes, image.bytes)
        ).forEach { (key, value) ->
            Row(Modifier.fillMaxWidth().padding(top = 12.dp)) {
                Text(stringResource(key), Modifier.weight(1f), color = MaterialTheme.colorScheme.onSurfaceVariant)
                Text(value)
            }
        }
    }
}

private fun viewerKey(
    event: KeyEvent,
    zoom: ViewerZoom,
    page: (Int) -> Unit,
    close: () -> Unit,
    copy: (() -> Unit)?
): Boolean {
    fun pan(x: Float, y: Float) = zoom.gesture(zoom.view.center, Offset(x, y), 1f)
    when (event.keyCode) {
        KeyEvent.KEYCODE_C -> if (event.isCtrlPressed && event.repeatCount == 0 && copy != null) copy() else return false
        KeyEvent.KEYCODE_ESCAPE -> close()
        KeyEvent.KEYCODE_PAGE_UP -> page(-1)
        KeyEvent.KEYCODE_PAGE_DOWN -> page(1)
        KeyEvent.KEYCODE_DPAD_LEFT -> if (zoom.fitted) page(-1) else pan(48f, 0f)
        KeyEvent.KEYCODE_DPAD_RIGHT -> if (zoom.fitted) page(1) else pan(-48f, 0f)
        KeyEvent.KEYCODE_DPAD_UP -> pan(0f, 48f)
        KeyEvent.KEYCODE_DPAD_DOWN -> pan(0f, -48f)
        KeyEvent.KEYCODE_PLUS, KeyEvent.KEYCODE_EQUALS -> zoom.step(true)
        KeyEvent.KEYCODE_MINUS -> zoom.step(false)
        KeyEvent.KEYCODE_0 -> zoom.setScale(zoom.fit)
        KeyEvent.KEYCODE_1 -> zoom.setScale(1f)
        else -> return false
    }
    return true
}
