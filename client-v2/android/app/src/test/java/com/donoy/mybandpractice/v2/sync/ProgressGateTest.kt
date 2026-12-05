package com.donoy.mybandpractice.v2.sync

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ProgressGateTest {
    @Test
    fun passesAnUpdateEveryHundredMilliseconds() {
        val gate = ProgressGate()
        assertTrue(gate.allow(0, 16, 1600))
        assertFalse(gate.allow(30, 32, 1600))
        assertFalse(gate.allow(80, 48, 1600))
        assertTrue(gate.allow(100, 64, 1600))
        assertFalse(gate.allow(160, 80, 1600))
        assertTrue(gate.allow(200, 96, 1600))
    }

    @Test
    fun theEndOfTheTransferPassesWheneverItComes() {
        val gate = ProgressGate()
        assertTrue(gate.allow(0, 800, 1600))
        assertTrue(gate.allow(5, 1600, 1600))
    }
}
