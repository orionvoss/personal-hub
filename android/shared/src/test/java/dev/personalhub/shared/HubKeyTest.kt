package dev.personalhub.shared

import org.junit.Assert.*
import org.junit.Test

class HubKeyTest {
    @Test fun webLoginVector() {
        assertEquals("phuba1_cb86f27afc113f3534b3ded705b3c9abb6658abecf98684718315ebac38d9142", HubKey.auth("phubk2_" + "01".repeat(32)))
    }
}
