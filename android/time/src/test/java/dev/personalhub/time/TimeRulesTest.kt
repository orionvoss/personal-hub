package dev.personalhub.time

import java.time.LocalDateTime
import org.junit.Assert.*
import org.junit.Test

class TimeRulesTest {
    @Test fun timestampPrecisionIsNotReduced() {
        assertEquals(123456789, TimeRules.instant("2026-11-11T01:02:03.123456789Z").nano)
        assertTrue(runCatching { TimeRules.instant("2026-11-11T01:02Z") }.isFailure)
    }
    @Test fun daylightSavingRequiresExplicitOffset() {
        assertTrue(runCatching { TimeRules.localCandidates(LocalDateTime.parse("2026-03-08T02:30"), "America/New_York") }.isFailure)
        assertEquals(2, TimeRules.localCandidates(LocalDateTime.parse("2026-11-01T01:30"), "America/New_York").size)
    }
    @Test fun stableOccurrenceIdentity() {
        assertEquals(TimeRules.occurrenceId("daily", "2026-11-11"), TimeRules.occurrenceId("daily", "2026-11-11"))
        assertNotEquals(TimeRules.occurrenceId("daily", "2026-11-11"), TimeRules.occurrenceId("daily", "2026-11-12"))
        assertEquals(64, TimeRules.occurrenceId("daily", "2026-11-11").length)
    }
}
