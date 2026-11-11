package dev.personalhub.finance

import org.junit.Assert.*
import org.junit.Test

class ExactMoneyTest {
    @Test fun precisionAndCanonicalization() {
        assertEquals(1L, ExactMoney.units("0.00000001"))
        assertEquals("1.23", ExactMoney.canonical("+0001.230000000"))
        assertEquals("0", ExactMoney.canonical("-0.00000000"))
        assertEquals(Long.MIN_VALUE, ExactMoney.units("-92233720368.54775808"))
        assertEquals(Long.MAX_VALUE, ExactMoney.units("92233720368.54775807"))
        listOf("92233720368.54775808", "0.000000001", "1e2", " 1", "1 ").forEach {
            assertTrue(it, runCatching { ExactMoney.units(it) }.isFailure)
        }
    }
    @Test fun calculatorNeverRoundsToFit() {
        assertEquals("0.3", ExactMoney.calculate("0.1+0.2"))
        assertEquals("0.00000001", ExactMoney.calculate("0.00000002/2"))
        assertTrue(runCatching { ExactMoney.calculate("1/3") }.isFailure)
        assertTrue(runCatching { ExactMoney.calculate("1/0") }.isFailure)
    }
    @Test fun periodIdentityIsStableAndSeparated() {
        assertEquals(billIdentity("rent", "2026-11"), billIdentity("rent", "2026-11"))
        assertNotEquals(billIdentity("rent", "2026-11"), billIdentity("rent", "2026-11", true))
        assertEquals(64, billIdentity("rent", "2026-11").length)
    }
}
