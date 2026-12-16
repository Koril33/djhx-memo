package app.djhx.memo

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class SettingsPageTest {
    @Test fun unfinishedBootstrapKeepsScheduleAndInspectionAvailableButBlocksBackupAndDatasetSwitch() {
        val access = DataSettingsAccess(modelBusy = false, bootstrapPending = true, filesBusy = false)
        assertTrue(access.canConfigure)
        assertFalse(access.canUseBackupFiles)
    }

    @Test fun fileWorkDoesNotBlockConfigurationAndIdleAllowsAllActions() {
        val busy = DataSettingsAccess(modelBusy = false, bootstrapPending = false, filesBusy = true)
        assertTrue(busy.canConfigure)
        assertFalse(busy.canUseBackupFiles)
        val idle = DataSettingsAccess(modelBusy = false, bootstrapPending = false, filesBusy = false)
        assertTrue(idle.canConfigure)
        assertTrue(idle.canUseBackupFiles)
    }

    @Test fun busyModelBlocksConfigurationAndFileActions() {
        val access = DataSettingsAccess(modelBusy = true, bootstrapPending = false, filesBusy = false)
        assertFalse(access.canConfigure)
        assertFalse(access.canUseBackupFiles)
    }

    @Test fun externalEntriesKeepTheirOwnDestinations() {
        assertEquals(SettingsPage.OVERVIEW, SettingsPage.fromEntry("display"))
        assertEquals(SettingsPage.SPACES, SettingsPage.fromEntry("spaces"))
        assertEquals(SettingsPage.DEVICES, SettingsPage.fromEntry("devices"))
        assertEquals(SettingsPage.TRANSFER, SettingsPage.fromEntry("transfer"))
        assertEquals(SettingsPage.TRANSFER, SettingsPage.fromEntry("data"))
        assertEquals(SettingsPage.UPDATES, SettingsPage.fromEntry("updates"))
        assertEquals(SettingsPage.OVERVIEW, SettingsPage.fromEntry("unknown"))
    }

    @Test fun packageDetailsDoNotTreatEveryUnavailableInstallerAsAValidationFailure() {
        assertEquals(R.string.settings_no_package, packageVerificationLabel("up_to_date", false, false, false))
        assertEquals(R.string.settings_no_package, packageVerificationLabel("available", false, false, false))
        assertEquals(R.string.settings_pending_package, packageVerificationLabel("available", true, false, false))
        assertEquals(R.string.settings_pending_package, packageVerificationLabel("ready", false, false, false))
        assertEquals(R.string.update_package_unverified, packageVerificationLabel("ready", false, false, true))
        assertEquals(R.string.update_package_verified, packageVerificationLabel("ready", false, true, false))
    }
}
