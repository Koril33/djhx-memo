package app.djhx.memo

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class UpdateCoordinationTest {
    private val target = UpdateIdentity("site.djhx.memo", "1.2.3", 42, "f".repeat(64))

    @Test fun onlyAnExactRunningApplicationCanConfirmAnAttempt() {
        val app = target.applicationId
        assertEquals(InstallationResult.MATCH, target.resultFor(app, "1.2.3", 42))
        assertEquals(InstallationResult.SUPERSEDED, target.resultFor(app, "2.0.0", 43))
        assertEquals(InstallationResult.UNKNOWN, target.resultFor(app, "1.2.3", 41))
        assertEquals(InstallationResult.UNKNOWN, target.resultFor(app, "1.2.4", 42))
        assertEquals(InstallationResult.UNKNOWN, target.resultFor("other", "1.2.3", 42))
        assertEquals(InstallationResult.UNKNOWN, target.copy(sha256 = "").resultFor(app, "1.2.3", 42))
        assertFalse(target == target.copy(sha256 = "a".repeat(64)))
    }

    @Test fun stopInvalidatesBothQueuedDownloadAndReturnFromAPriorCheck() {
        val activation = UpdateActivation(4500L)
        activation.change(true)
        val ticket = activation.generation
        assertTrue(activation.current(ticket))
        assertEquals(4500L, activation.remaining(10L, false))
        activation.change(false)
        assertFalse(activation.current(ticket))
        activation.change(true)
        assertFalse(activation.current(ticket))
        assertTrue(activation.current(activation.generation))
        val pendingVerification = activation.generation
        activation.change(true)
        assertFalse(activation.current(pendingVerification))
        assertEquals(2000L, activation.remaining(2510L, false))
        assertEquals(0L, activation.remaining(8 * 3600000L, false))
    }

    @Test fun installationRecoveryDoesNotConsumeTheStartupDelay() {
        val activation = UpdateActivation(9000L)
        activation.change(true)
        activation.remaining(100L, true)
        assertEquals(9000L, activation.remaining(60000L, false))
        assertEquals(0L, activation.remaining(69000L, false))
    }

    @Test fun switchedToAutomaticNeverRestoresOldMeteredPermission() {
        assertEquals("any", policyForMode("manual", "any"))
        assertEquals("unmetered", policyForMode("auto", "any"))
        assertEquals("unmetered", policyForMode("auto", "notify"))
        assertEquals("notify", policyForMode("notify", "any"))
    }

    @Test fun lateProgressAndAnotherServiceCannotOverwriteNewerState() {
        val order = UpdateSnapshotOrder()
        assertTrue(order.accept("one", 1))
        assertTrue(order.accept("one", 5))
        assertFalse(order.accept("one", 4))
        assertFalse(order.accept("two", 6))
        assertTrue(order.accept("one", 5))
        assertTrue(order.accept("one", 7))
    }

    @Test fun storageWorkAndInstallIntentsAreMutuallyExclusiveUntilAllWorkersExit() {
        val gate = UpdateExclusion()
        assertTrue(gate.enterStorage())
        assertTrue(gate.enterStorage())
        assertFalse(gate.beginInstallation())
        gate.leaveStorage()
        assertFalse(gate.beginInstallation())
        gate.leaveStorage()
        assertTrue(gate.beginInstallation())
        assertFalse(gate.beginInstallation())
        assertFalse(gate.enterStorage())
        gate.finishInstallation()
        assertTrue(gate.enterStorage())
        gate.leaveStorage()
    }
}
