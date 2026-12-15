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
        assertEquals(8f, max.scale * fitScale(view, image), 0f)
        assertEquals(ImageTransform(), max.gesture(view, image, center, Offset.Zero, 1f / max.scale))
        assertEquals(.1f, max.gesture(view, image, center, Offset.Zero, .001f).scale * fitScale(view, image), .0001f)
    }

    @Test fun longScreenshotFitsAndZoomsToTheTappedArea() {
        val zoom = ViewerZoom(Size(300f, 6000f))
        zoom.resize(view)
        assertEquals(10, zoom.percent)
        zoom.doubleTap(Offset(180f, 500f))
        assertEquals(100, zoom.percent)
        assertEquals(Offset(0f, -1800f), zoom.transform.offset)
        zoom.resize(Size(600f, 400f))
        assertEquals(100, zoom.percent)
        zoom.doubleTap(center)
        assertEquals(ImageTransform(), zoom.transform)
    }

    @Test fun smallImagesStartUnscaledAndDoubleTapToTwoHundredPercent() {
        val zoom = ViewerZoom(Size(80f, 60f))
        zoom.resize(view)
        assertEquals(100, zoom.percent)
        zoom.doubleTap(center)
        assertEquals(200, zoom.percent)
        zoom.step(false)
        assertEquals(150, zoom.percent)
        zoom.doubleTap(center)
        assertEquals(100, zoom.percent)
    }
}
