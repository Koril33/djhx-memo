package app.djhx.memo

import org.junit.Assert.assertNotSame
import org.junit.Assert.assertSame
import org.junit.Test

class ImageClipEpochTest {
    @Test fun profileOrSessionRevocationFencesDelayedOutput() {
        val session = ShareBinding("profile", "session")
        ImageClip.bind("profile", session, "1")
        val original = ImageClip.epoch
        ImageClip.bind("profile", session.copy(), "1")
        assertSame(original, ImageClip.epoch)
        ImageClip.bind("profile", null, "1")
        assertNotSame(original, ImageClip.epoch)
        val loggedOut = ImageClip.epoch
        ImageClip.bind("profile", null, "2")
        assertNotSame(loggedOut, ImageClip.epoch)
        val changed = ImageClip.epoch
        ImageClip.bind("local", null, "2")
        ImageClip.bind("profile", null, "2")
        assertNotSame(changed, ImageClip.epoch)
        ImageClip.bind(null, null, null)
    }
}
