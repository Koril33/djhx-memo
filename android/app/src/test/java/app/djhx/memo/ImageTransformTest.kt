package app.djhx.memo

import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import org.junit.Assert.assertEquals
import org.junit.Test

class ImageTransformTest {
    private val view = Size(400f, 600f)
    private val image = Size(800f, 400f)
    private val center = Offset(200f, 300f)

    @Test fun pinchKeepsFocusAndDoesNotPanIntoLetterbox() {
        val zoomed = ImageTransform().gesture(view, image, Offset(300f, 300f), Offset.Zero, 2f)
        assertEquals(ImageTransform(2f, Offset(-100f, 0f)), zoomed)
        assertEquals(Offset(200f, 0f), zoomed.gesture(view, image, center, Offset(900f, 70f), 1f).offset)
    }

    @Test fun zoomIsBoundedAndFitRecentres() {
        val max = ImageTransform().gesture(view, image, center, Offset(10f, 20f), 40f)
        assertEquals(8f, max.scale, 0f)
        assertEquals(ImageTransform(), max.gesture(view, image, center, Offset.Zero, .01f))
    }
}
