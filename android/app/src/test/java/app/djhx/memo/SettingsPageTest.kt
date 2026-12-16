package app.djhx.memo

import org.junit.Assert.assertEquals
import org.junit.Test

class SettingsPageTest {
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
