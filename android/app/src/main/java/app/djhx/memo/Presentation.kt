package app.djhx.memo

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.res.Configuration
import android.os.Build
import android.view.Window
import android.view.WindowManager
import android.widget.Toast
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.*
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.compose.ui.window.DialogWindowProvider
import androidx.core.view.WindowCompat
import uniffi.djhx_memo_core.CoreException
import uniffi.djhx_memo_core.NativePreferences
import uniffi.djhx_memo_core.PresentationPreferences
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import java.util.Locale

internal const val DEFAULT_SERVER = "https://memo.djhx.site"

/** 本设备展示偏好；不进入笔记数据库、协议或导出。 */
data class DisplayPreferences(
    val language: String = "system",
    val theme: String = "system",
    val timeZone: String = "Asia/Shanghai"
)

/** 使用平台私有偏好持久保存，更新 Compose 状态而不重建 Activity 或编辑器。 */
class PresentationStore(context: Context) {
    private val app = context.applicationContext
    private val storage = app.getSharedPreferences("presentation", Context.MODE_PRIVATE)
    private val native by lazy {
        NativePreferences((app as? MemoApplication)?.storagePaths ?: openNativeStorage(app))
    }
    var serverDraft: String
        get() = storage.getString("serverDraft", DEFAULT_SERVER) ?: DEFAULT_SERVER
        set(value) { storage.edit().putString("serverDraft", value).apply() }
    var preferences by mutableStateOf(
        try {
            native.presentation().let { DisplayPreferences(it.language, it.theme, it.timeZone) }
        } catch (_: CoreException) {
            DisplayPreferences()
        }
    )
        private set

    fun update(value: DisplayPreferences) {
        try {
            native.setPresentation(
                native.presentation().copy(
                    language = value.language,
                    theme = value.theme,
                    timeZone = value.timeZone,
                ),
            )
        } catch (_: CoreException) {
            Toast.makeText(app, R.string.preferences_storage_failed, Toast.LENGTH_SHORT).show()
        }
        preferences = value
    }

    internal fun validateDocument(bytes: ByteArray) = native.validateDocument(bytes)

    internal fun exportDocument(): ByteArray = native.exportDocument()

    internal fun applyImported(display: PresentationPreferences) {
        preferences = DisplayPreferences(display.language, display.theme, display.timeZone)
    }
}

internal fun displayLocale(language: String, system: Locale): Locale = when (language) {
    "zh-CN" -> Locale.SIMPLIFIED_CHINESE
    "en" -> Locale.ENGLISH
    else -> if (system.language == "zh") Locale.SIMPLIFIED_CHINESE else Locale.ENGLISH
}

internal fun displayZone(timeZone: String): ZoneId =
    if (timeZone == "system") ZoneId.systemDefault() else ZoneId.of(timeZone)

internal fun displayDark(theme: String, system: Boolean): Boolean = when (theme) {
    "dark" -> true
    "light" -> false
    else -> system
}

internal fun displayTime(value: String?, locale: Locale, zone: ZoneId): String = try {
    if (value.isNullOrBlank() || value == "null") {
        "—"
    } else {
        DateTimeFormatter.ofLocalizedDateTime(FormatStyle.MEDIUM, FormatStyle.SHORT)
            .withLocale(locale).withZone(zone).format(Instant.parse(value))
    }
} catch (_: java.time.DateTimeException) { "—" }

internal val LocalPresentation = staticCompositionLocalOf<PresentationStore> { error("PresentationStore missing") }
internal val LocalDisplayLocale = staticCompositionLocalOf { Locale.ENGLISH }
internal val LocalDisplayZone = staticCompositionLocalOf { ZoneId.of("Asia/Shanghai") }
internal val LocalDarkAppearance = staticCompositionLocalOf { false }

@Composable
internal fun MemoPresentation(store: PresentationStore, content: @Composable () -> Unit) {
    val systemConfiguration = LocalConfiguration.current
    val context = LocalContext.current
    val prefs = store.preferences
    val locale = displayLocale(prefs.language, systemConfiguration.locales[0])
    val systemDark = isSystemInDarkTheme()
    val dark = displayDark(prefs.theme, systemDark)
    val configuration = remember(systemConfiguration, locale) {
        Configuration(systemConfiguration).apply { setLocale(locale) }
    }
    // 保留 Activity 作为 ContextWrapper 的 base，供系统文档选择器、Dialog 和返回事件查找宿主。
    val localizedContext = remember(context, configuration) {
        android.view.ContextThemeWrapper(context, R.style.Theme_Memo).apply {
            applyOverrideConfiguration(configuration)
        }
    }
    var systemZone by remember { mutableStateOf(ZoneId.systemDefault()) }
    DisposableEffect(context) {
        val receiver = object : BroadcastReceiver() {
            override fun onReceive(context: Context?, intent: Intent?) { systemZone = ZoneId.systemDefault() }
        }
        context.registerReceiver(receiver, IntentFilter(Intent.ACTION_TIMEZONE_CHANGED))
        onDispose { context.unregisterReceiver(receiver) }
    }
    val zone = if (prefs.timeZone == "system") systemZone else displayZone(prefs.timeZone)
    val colors = if (dark) {
        darkColorScheme(
            primary = Color(0xFF91BBA7), onPrimary = Color(0xFF1D211F),
            secondary = Color(0xFFA5AEA5), background = Color(0xFF1D211F),
            onBackground = Color(0xFFE7EBE6), surface = Color(0xFF242A26),
            onSurface = Color(0xFFE7EBE6), surfaceVariant = Color(0xFF2A312C),
            onSurfaceVariant = Color(0xFFA5AEA5), outline = Color(0xFF737D74),
            outlineVariant = Color(0xFF373E38), surfaceTint = Color(0xFF91BBA7),
            primaryContainer = Color(0xFF304638), onPrimaryContainer = Color(0xFFE7EBE6),
            surfaceContainer = Color(0xFF242A26), surfaceContainerLow = Color(0xFF242A26),
            surfaceContainerHigh = Color(0xFF2A312C), surfaceContainerHighest = Color(0xFF303831)
        )
    } else {
        lightColorScheme(
            primary = Color(0xFF3D7963), onPrimary = Color(0xFFFCFBF8),
            secondary = Color(0xFF6B726B), background = Color(0xFFF7F6F2),
            onBackground = Color(0xFF292E2B), surface = Color(0xFFFCFBF8),
            onSurface = Color(0xFF292E2B), surfaceVariant = Color(0xFFEAF0E9),
            onSurfaceVariant = Color(0xFF6B726B), outline = Color(0xFFA4ACA3),
            outlineVariant = Color(0xFFE5E7DE), surfaceTint = Color(0xFF3D7963),
            primaryContainer = Color(0xFFEAF0E9), onPrimaryContainer = Color(0xFF292E2B),
            surfaceContainer = Color(0xFFFCFBF8), surfaceContainerLow = Color(0xFFFCFBF8),
            surfaceContainerHigh = Color(0xFFF3F2ED), surfaceContainerHighest = Color(0xFFEAF0E9)
        )
    }
    CompositionLocalProvider(
        LocalContext provides localizedContext,
        LocalConfiguration provides configuration,
        LocalPresentation provides store,
        LocalDisplayLocale provides locale,
        LocalDisplayZone provides zone,
        LocalDarkAppearance provides dark
    ) {
        MaterialTheme(colorScheme = colors, content = content)
    }
}

/** 固定资源及插值参数，语言改变时重新解析，不缓存已翻译的错误消息。 */
data class UiText(val resource: Int, val arguments: List<Any> = emptyList(), val quantity: Int? = null) {
    @Suppress("SpreadOperator")
    fun resolve(context: Context): String = if (quantity == null) {
        context.getString(resource, *arguments.toTypedArray())
    } else {
        context.resources.getQuantityString(resource, quantity, *arguments.toTypedArray())
    }
}

@Composable
internal fun formattedTime(
    value: String?
): String = displayTime(value, LocalDisplayLocale.current, LocalDisplayZone.current)

/** 透明栏后由 Compose 绘制主题背景。显式主题可能与系统相反，每个窗口单独更新图标对比度。 */
@Composable
internal fun ThemeSystemBars(window: Window, edgeToEdge: Boolean = true) {
    val dark = LocalDarkAppearance.current
    SideEffect {
        if (edgeToEdge) {
            // Android 15 起目标 SDK 35+ 已强制透明状态栏，旧版对话框仍须明确清除系统底色。
            if (android.os.Build.VERSION.SDK_INT < 35) {
                window.statusBarColor = android.graphics.Color.TRANSPARENT
                window.navigationBarColor = android.graphics.Color.TRANSPARENT
                window.isStatusBarContrastEnforced = false
            }
            window.isNavigationBarContrastEnforced = false
        }
        WindowCompat.getInsetsController(window, window.decorView).apply {
            isAppearanceLightStatusBars = !dark
            isAppearanceLightNavigationBars = !dark
        }
    }
}

/** 全屏窗口由 Compose 的 safeDrawing 避让系统栏与挖孔，窗口再避让一次会裁掉横屏右侧与底部内容。 */
private fun Window.configureFullScreenDialog() {
    clearFlags(WindowManager.LayoutParams.FLAG_DIM_BEHIND)
    // Dialog 铺满屏幕时系统以它决定栏背景，缺少此标志会在部分显示缩放下强制使用不透明黑栏。
    addFlags(WindowManager.LayoutParams.FLAG_DRAWS_SYSTEM_BAR_BACKGROUNDS)
    attributes = attributes.apply {
        width = WindowManager.LayoutParams.MATCH_PARENT
        height = WindowManager.LayoutParams.MATCH_PARENT
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            setFitInsetsTypes(0)
            layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS
        } else {
            flags = flags or WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN or
                WindowManager.LayoutParams.FLAG_LAYOUT_INSET_DECOR
            layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES
        }
    }
}

/** Dialog 是独立 Android window，显式重新提供最新配置，避免宿主缓存初次打开时的语言。 */
@Composable
internal fun LocalizedDialog(
    onDismissRequest: () -> Unit,
    properties: DialogProperties = DialogProperties(),
    content: @Composable () -> Unit
) {
    val context = LocalContext.current
    val configuration = LocalConfiguration.current
    Dialog(onDismissRequest = onDismissRequest, properties = properties) {
        val window = (LocalView.current.parent as? DialogWindowProvider)?.window
        if (window != null) {
            if (!properties.decorFitsSystemWindows) {
                LaunchedEffect(window) { window.configureFullScreenDialog() }
            }
            ThemeSystemBars(window, edgeToEdge = !properties.decorFitsSystemWindows)
        }
        CompositionLocalProvider(
            LocalContext provides context,
            LocalConfiguration provides configuration,
            content = content
        )
    }
}

@Composable
internal fun profileLabel(profile: org.json.JSONObject?): String {
    val context = LocalContext.current
    val label = profile?.optString("label").orEmpty()
    return when (profile?.optString("kind")) {
        "account" -> label
        "recovery" -> if (label.startsWith("恢复空间 · ")) {
            context.getString(
                R.string.recovery_profile,
                profile.optString("username"),
                formattedTime(label.substringAfterLast(" · "))
            )
        } else {
            label
        }
        else -> label.takeIf { it.isNotEmpty() && it != "本机笔记" } ?: context.getString(R.string.local_notes)
    }
}

/** 紧凑空间标识不显示完整服务器；账号归属在设置与复制确认中仍完整可见。 */
@Composable
internal fun shortProfileLabel(profile: org.json.JSONObject?): String = when (profile?.optString("kind")) {
    "account" -> profile.optString("username")
    "recovery" -> androidx.compose.ui.res.stringResource(R.string.recovery_short)
    else -> profileLabel(profile)
}

internal fun noteExcerpt(content: String): String = content.lineSequence().dropWhile { it.isBlank() }.drop(1)
    .firstOrNull { it.isNotBlank() }.orEmpty()
