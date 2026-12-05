package com.donoy.mybandpractice.v2

import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Test

class DebouncedWriteTest {
    @Test
    fun writesOnceTheValuesSettle() = runBlocking {
        val writes = mutableListOf<String>()
        val write = DebouncedWrite(this, settleMs = 300)
        repeat(20) { write.post { writes += "v$it" } }
        delay(100)
        assertEquals(emptyList<String>(), writes)
        delay(500)
        assertEquals(listOf("v19"), writes)
    }

    @Test
    fun flushWritesWhatIsStillWaiting() = runBlocking {
        val writes = mutableListOf<String>()
        val write = DebouncedWrite(this, settleMs = 300)
        write.post { writes += "a" }
        write.post { writes += "b" }
        write.flush()
        assertEquals(listOf("b"), writes)
        delay(600)
        write.flush()
        assertEquals(listOf("b"), writes)
    }

    @Test
    fun aChangeAfterAWriteWaitsForItsOwnDelay() = runBlocking {
        val writes = mutableListOf<String>()
        val write = DebouncedWrite(this, settleMs = 300)
        write.post { writes += "a" }
        delay(500)
        write.post { writes += "b" }
        delay(100)
        assertEquals(listOf("a"), writes)
        delay(500)
        assertEquals(listOf("a", "b"), writes)
    }
}
