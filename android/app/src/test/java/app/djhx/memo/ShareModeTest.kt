package app.djhx.memo

import org.junit.Assert.assertEquals
import org.junit.Test

class ShareModeTest {
    @Test fun pausedLinksCanOnlyBeStopped() {
        assertEquals(ShareMode.PAUSED, shareMode(false, true, true, null))
        assertEquals(ShareMode.PAUSED, shareMode(true, true, true, "rotate"))
        assertEquals(ShareMode.REVOKE, shareMode(true, true, false, "revoke"))
    }

    @Test fun newOrReplacedLinksRequireACurrentSnapshot() {
        assertEquals(ShareMode.PENDING, shareMode(false, false, false, null))
        assertEquals(ShareMode.CREATE, shareMode(false, false, true, null))
        assertEquals(ShareMode.ACTIVE, shareMode(true, false, false, "rotate"))
        assertEquals(ShareMode.ROTATE, shareMode(true, false, true, "rotate"))
        assertEquals(ShareMode.ACTIVE, shareMode(true, false, true, null))
        assertEquals(ShareMode.REVOKE, shareMode(true, false, true, "revoke"))
    }
}
