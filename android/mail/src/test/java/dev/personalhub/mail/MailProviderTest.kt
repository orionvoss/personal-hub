package dev.personalhub.mail

import org.junit.Assert.*
import org.junit.Test

class MailProviderTest {
    @Test fun authorizationReturnIsOnlyTheFixedNativeLocation() {
        assertTrue(isMailAuthorizationReturn("dev.personalhub.mail://oauth/complete"))
        assertTrue(isMailAuthorizationReturn("dev.personalhub.mail://oauth/complete?authorization=failed"))
        listOf(null, "https://oauth/complete", "dev.personalhub.mail://elsewhere/complete",
            "dev.personalhub.mail://user@oauth/complete", "dev.personalhub.mail://oauth:80/complete",
            "dev.personalhub.mail://oauth/complete/other", "dev.personalhub.mail://oauth/complete#token",
            "dev.personalhub.mail://oauth/complete%2fother").forEach { assertFalse(it, isMailAuthorizationReturn(it)) }
    }
    @Test fun onlySupportedRemoteLabelsCanBecomeOperationDestinations() {
        assertTrue(gmailCanChooseDestination("ALL_MAIL"))
        assertTrue(gmailCanChooseDestination("INBOX"))
        assertTrue(gmailCanChooseDestination("TRASH"))
        assertTrue(gmailCanChooseDestination("SPAM"))
        assertTrue(gmailCanChooseDestination("Label_42"))
        assertFalse(gmailCanChooseDestination("SENT"))
        assertFalse(gmailCanChooseDestination("DRAFT"))
        assertFalse(gmailCanChooseDestination("IMPORTANT"))
    }
}
