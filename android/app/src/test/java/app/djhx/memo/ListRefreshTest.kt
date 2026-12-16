package app.djhx.memo

import org.junit.Assert.assertEquals
import org.junit.Test

class ListRefreshTest {
    @Test fun onlyWritableAccountListsWithKnownStateAcceptPulls() {
        for (state in listOf("synced", "pending", "offline", "error", "syncing")) {
            assertEquals(ListRefreshAction.DISABLED, listRefreshAction(false, false, false, state, true))
            assertEquals(ListRefreshAction.DISABLED, listRefreshAction(true, true, false, state, true))
            assertEquals(ListRefreshAction.DISABLED, listRefreshAction(true, false, true, state, true))
        }
        for (state in listOf("auth_required", "recovery_required", "local", "new-state", null)) {
            assertEquals(ListRefreshAction.DISABLED, listRefreshAction(true, false, false, state, true))
        }
    }

    @Test fun existingRoundsAreObservedAndOfflineErrorsAreRetryableAfterReconnect() {
        for (online in listOf(false, true)) {
            assertEquals(ListRefreshAction.FOLLOW, listRefreshAction(true, false, false, "syncing", online))
        }
        for (state in listOf("synced", "pending", "offline", "error")) {
            assertEquals(ListRefreshAction.OFFLINE, listRefreshAction(true, false, false, state, false))
            assertEquals(ListRefreshAction.REQUEST, listRefreshAction(true, false, false, state, true))
        }
    }
}
