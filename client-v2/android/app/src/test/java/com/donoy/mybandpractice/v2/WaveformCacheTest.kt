package com.donoy.mybandpractice.v2

import org.junit.Assert.assertTrue
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File

class WaveformCacheTest {
    @get:Rule
    val folder = TemporaryFolder()

    private fun cacheIn(store: File) = WaveformCache().apply { this.store = store }

    @Test
    fun forgetsTheLeastRecentlyUsedFirst() {
        val cache = WaveformCache(capacity = 2)
        val a = FloatArray(1)
        val b = FloatArray(2)
        val c = FloatArray(3)
        cache.put("a", a)
        cache.put("b", b)
        cache.put("c", c)
        assertNull(cache.get("a"))
        assertEquals(2, cache.size)

        // Looking at b made c the one that was used longest ago.
        assertSame(cache.get("b"), b)
        cache.put("d", FloatArray(4))
        assertNull(cache.get("c"))
        assertSame(cache.get("b"), b)
        assertSame(cache.get("d"), cache.get("d"))
    }

    @Test
    fun theSameKeyKeepsOneWaveform() {
        val cache = WaveformCache()
        cache.put("song.ogg:10:20", FloatArray(1))
        val again = FloatArray(2)
        cache.put("song.ogg:10:20", again)
        assertEquals(1, cache.size)
        assertSame(again, cache.get("song.ogg:10:20"))
    }

    @Test
    fun aWaveformOutlivesTheProcess() {
        val store = folder.newFolder("waveforms")
        val waveform = FloatArray(140) { it / 139f }
        cacheIn(store).put("/songs/a.ogg:6106805:1787234139", waveform)

        // The next run of the app: nothing in memory, the waveform in the file.
        val cache = cacheIn(store)
        assertNull(cache.get("/songs/a.ogg:6106805:1787234139"))
        assertTrue(cache.load("/songs/a.ogg:6106805:1787234139")!!.contentEquals(waveform))
        // Once read it is one of this process's waveforms.
        assertSame(cache.load("/songs/a.ogg:6106805:1787234139"), cache.get("/songs/a.ogg:6106805:1787234139"))
        assertNull(cache.load("/songs/b.ogg:6106805:1787234139"))
        assertEquals(1, store.listFiles()!!.size)
    }

    @Test
    fun aFileIsReadForItsKeyOnly() {
        val store = folder.newFolder("waveforms")
        val cache = cacheIn(store)
        cache.put("a", floatArrayOf(0.5f, 0.25f))
        // Another key whose hashed name came out the same would find this file under its name.
        val name = "${WaveformCache.fileName("a")}.wave"
        val other = File(store, "${WaveformCache.fileName("b")}.wave")
        other.writeBytes(File(store, name).readBytes())
        assertNull(cache.load("b"))
    }

    @Test
    fun aDamagedFileIsIgnored() {
        val store = folder.newFolder("waveforms")
        val key = "/songs/a.ogg:10:20"
        File(store, "${WaveformCache.fileName(key)}.wave").writeBytes(byteArrayOf(1, 2, 3))
        assertNull(cacheIn(store).load(key))
    }

    @Test
    fun withoutAStoreThereAreOnlyTheWaveformsOfThisProcess() {
        val cache = WaveformCache()
        cache.put("a", floatArrayOf(0.75f))
        assertSame(cache.get("a"), cache.load("a"))
        assertNull(WaveformCache().load("a"))
    }
}
