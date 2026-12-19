package app.djhx.memo

import androidx.compose.foundation.clickable
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import org.commonmark.node.Image
import org.commonmark.node.Text as ImageText

internal val LocalImageStatus = compositionLocalOf { PreviewPages(emptyList(), null) }
private val localReference = Regex(
    """djhx:attachment/sha256/([a-f0-9]{64})(?:\?[a-z0-9-]++=[a-zA-Z0-9._~-]*+(?:&[a-z0-9-]++=[a-zA-Z0-9._~-]*+)*+)?"""
)

internal fun localImageDigest(destination: String): String? =
    localReference.matchEntire(destination)?.groupValues?.get(1)

/** Presentation only. No URI classification grants access to an image. */
internal data class ImageLabels(val local: String, val invalid: String, val external: String) {
    fun label(destination: String): String = when {
        destination.startsWith("https://", true) || destination.startsWith("http://", true) -> external
        localReference.matches(destination) -> local
        else -> invalid
    }
}

@Composable
internal fun imageLabels(pages: PreviewPages) = ImageLabels(
    stringResource(pages.hint),
    stringResource(R.string.image_invalid_reference),
    stringResource(R.string.image_external_paused)
)

@Composable
internal fun MissingImage(image: Image, pages: PreviewPages) {
    val labels = imageLabels(pages)
    val message = labels.label(image.destination)
    val alt = (image.firstChild as? ImageText)?.literal.orEmpty()
    val text = if (alt.isBlank()) message else "$alt · $message"
    if (message == labels.local && pages.retry != null) {
        val retry = stringResource(R.string.search_retry)
        Text("$text · $retry", Modifier.clickable(onClickLabel = retry, onClick = pages.retry))
    } else {
        Text(text)
    }
}
