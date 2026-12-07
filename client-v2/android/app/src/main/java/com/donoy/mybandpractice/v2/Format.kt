package com.donoy.mybandpractice.v2

import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.DataInputStream
import java.io.DataOutputStream
import java.io.File
import java.security.MessageDigest
import kotlin.math.abs
import kotlin.math.floor
import kotlin.math.log10
import kotlin.math.max
import kotlin.math.min
import kotlin.math.pow
import kotlin.math.sin

const val MAX_GAIN_DB = 6.0
const val MAX_GAIN = 1.995262314968879
const val UNITY_POS = 0.8
const val MIN_LOOP = 0.25
/** Bars of the waveform on the seek bar. */
const val WAVE_BARS = 140

val STEM_ORDER = listOf("vocals", "drums", "bass", "other")
val PITCH_PRESETS = listOf(-5, -2, -1, 0, 1, 2, 5)
val RATE_PRESETS = listOf(0.5, 0.75, 0.9, 1.0, 1.1, 1.25, 1.5)
val MARKER_PRESETS = listOf("Int", "1A", "1B", "1サビ", "2A", "2B", "2サビ", "Solo", "Out")

private val SEMITONES = listOf("C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B")
private val FLAT_TO_SHARP = mapOf("Db" to "C#", "Eb" to "D#", "Gb" to "F#", "Ab" to "G#", "Bb" to "A#")

fun clamp(n: Double, minV: Double, maxV: Double) = min(maxV, max(minV, n))
fun clampF(n: Float, minV: Float, maxV: Float) = min(maxV, max(minV, n))

fun posToGain(pos: Double): Double {
    val p = clamp(pos, 0.0, 1.0)
    if (p <= UNITY_POS) return p / UNITY_POS
    val db = ((p - UNITY_POS) / (1 - UNITY_POS)) * MAX_GAIN_DB
    return 10.0.pow(db / 20.0)
}

fun gainToPos(gain: Double): Double {
    val g = max(0.0, gain)
    if (g <= 1.0) return g * UNITY_POS
    val db = 20.0 * log10(min(g, MAX_GAIN))
    return UNITY_POS + (db / MAX_GAIN_DB) * (1 - UNITY_POS)
}

fun formatGain(gain: Double): String {
    if (gain <= 1.0) return "${kotlin.math.round(gain * 100).toInt()}%"
    return "+${"%.1f".format(20.0 * log10(gain))}dB"
}

fun formatDuration(seconds: Double?): String {
    if (seconds == null || !seconds.isFinite() || seconds < 0) return "–:––"
    val s = floor(seconds).toInt()
    return "${s / 60}:${(s % 60).toString().padStart(2, '0')}"
}

fun formatTimePrecise(seconds: Double?): String {
    if (seconds == null || !seconds.isFinite() || seconds < 0) return "0:00.0"
    val total = max(0.0, seconds)
    val m = floor(total / 60).toInt()
    val s = floor(total % 60).toInt()
    val t = floor((total % 1) * 10).toInt()
    return "$m:${s.toString().padStart(2, '0')}.$t"
}

fun formatBytes(n: Long): String {
    if (n < 1024) return "$n B"
    val units = listOf("KB", "MB", "GB")
    var v = n.toDouble() / 1024.0
    var i = 0
    while (v >= 1024 && i < units.lastIndex) {
        v /= 1024.0
        i++
    }
    return "${"%.1f".format(v)} ${units[i]}"
}

/** The name for a new mark: the first of the usual names that no mark has yet. */
fun nextMarkLabel(markers: List<Marker>): String {
    val used = markers.map { it.label }.toSet()
    return MARKER_PRESETS.firstOrNull { it !in used } ?: "M${markers.size + 1}"
}

/** How far from the playhead a mark may be to be offered as the one that was meant. */
const val MARK_NEAR_WINDOW = 5.0

/** The mark within [window] seconds of a time, the nearest one. */
fun markerNear(markers: List<Marker>, time: Double, window: Double = MARK_NEAR_WINDOW): Marker? =
    markers.filter { abs(it.time - time) <= window }.minByOrNull { abs(it.time - time) }

/**
 * Where the section that starts at [start] ends: at the next mark that leaves a loop long
 * enough to be one, or at the end of the song.
 */
fun sectionEnd(markers: List<Marker>, start: Double, duration: Double): Double =
    markers.asSequence().map { it.time }.filter { it > start + MIN_LOOP }.minOrNull() ?: duration

fun transposeChord(chord: String, semitones: Int): String {
    if (chord.isBlank() || chord == "N.C." || semitones == 0) return chord
    return NOTE_IN_CHORD.replace(chord) { match ->
        val raw = match.groupValues[1]
        val root = FLAT_TO_SHARP[raw] ?: raw
        val idx = SEMITONES.indexOf(root)
        if (idx < 0) raw else SEMITONES[(idx + semitones).mod(12)]
    }
}

// The patterns below are made once. Compiling one costs more than parsing a line with it,
// and a chord is transposed for every bar of the sheet, a lyric file read for every song.
private val NOTE_IN_CHORD = Regex("([A-G][b#]?)")
private val FRONT_MATTER = Regex("^---\\r?\\n[\\s\\S]*?\\r?\\n---\\r?\\n?")
private val LINE_END = Regex("\\r?\\n")
private val HEADING = Regex("^#{1,3}\\s+")
private val ONE_EMPHASIZED_LINE = Regex("^\\*[^*]+\\*$")
private val SECTION = Regex("^\\[[^]]+]$")

fun toLeadSheetNotation(chord: String): String {
    if (chord.isBlank() || chord == "N.C." || chord == "--" || chord == "X") return chord
    val slash = chord.indexOf('/')
    val base = if (slash >= 0) chord.substring(0, slash) else chord
    val bass = if (slash >= 0) chord.substring(slash + 1) else ""
    val (root, qual) = if (base.length >= 2 && (base[1] == '#' || base[1] == 'b')) {
        base.substring(0, 2) to base.substring(2)
    } else if (base.isNotEmpty()) {
        base.substring(0, 1) to base.substring(1)
    } else {
        "" to ""
    }
    val mapped = when (qual) {
        "maj7", "Maj7" -> "Δ7"
        "maj", "Maj" -> "Δ"
        "min7", "m7" -> "-7"
        "m7-5", "m7b5", "hdim7" -> "ø7"
        "dim7" -> "°7"
        "dim" -> "°"
        "aug" -> "+"
        "min6", "m6" -> "-6"
        "maj6" -> "6"
        "minmaj7", "mM7" -> "-Δ7"
        else -> qual
    }
    return root + mapped + if (bass.isNotEmpty()) "/$bass" else ""
}

sealed class LyricsBlock {
    data class Heading(val text: String) : LyricsBlock()
    data class Artist(val text: String) : LyricsBlock()
    data class Section(val text: String) : LyricsBlock()
    data class Stanza(val lines: List<String>) : LyricsBlock()
}

fun parseLyricsBlocks(markdown: String): List<LyricsBlock> {
    val body = markdown.trimStart('\uFEFF').replace(FRONT_MATTER, "").trim()
    val blocks = ArrayList<LyricsBlock>()
    val buf = ArrayList<String>()
    fun flush() {
        if (buf.isNotEmpty()) {
            blocks += LyricsBlock.Stanza(buf.toList())
            buf.clear()
        }
    }
    for (raw in body.split(LINE_END)) {
        val line = raw.trim()
        if (line.isEmpty()) {
            flush()
            continue
        }
        if (HEADING.containsMatchIn(line)) {
            flush()
            blocks += LyricsBlock.Heading(line.replace(HEADING, ""))
            continue
        }
        if (ONE_EMPHASIZED_LINE.matches(line)) {
            flush()
            blocks += LyricsBlock.Artist(line.substring(1, line.length - 1))
            continue
        }
        if (SECTION.matches(line)) {
            flush()
            blocks += LyricsBlock.Section(line)
            continue
        }
        buf += raw.trimEnd()
    }
    flush()
    return blocks
}

fun downsamplePeaks(hi: FloatArray, bars: Int): FloatArray {
    if (hi.isEmpty() || bars <= 0) return FloatArray(0)
    if (bars == hi.size) return hi
    val out = FloatArray(bars)
    val ratio = hi.size.toFloat() / bars.toFloat()
    for (i in 0 until bars) {
        val start = (i * ratio).toInt()
        val end = max(start + 1, ((i + 1) * ratio).toInt()).coerceAtMost(hi.size)
        var peak = 0f
        for (j in start until end) if (hi[j] > peak) peak = hi[j]
        out[i] = peak
    }
    return out
}

/**
 * The waveforms decoded so far, the least recently used gone first. With a [store] folder
 * there are also the ones decoded in earlier runs of the app, a few hundred bytes each.
 * Decoding the mix of a song keeps a core busy for a second, and coming back to a song
 * should not pay that again, not after a restart either.
 */
class WaveformCache(private val capacity: Int = 32) {
    /**
     * Where the waveforms go to outlive the process. Null until the app has opened its
     * files, and all there is without one is what this process decoded.
     */
    @Volatile
    var store: File? = null

    private val bars = object : LinkedHashMap<String, FloatArray>(16, 0.75f, true) {
        override fun removeEldestEntry(eldest: MutableMap.MutableEntry<String, FloatArray>): Boolean = size > capacity
    }

    val size: Int get() = bars.size

    /** The waveform of `key` decoded in this process, or null. */
    @Synchronized
    fun get(key: String): FloatArray? = bars[key]

    /** The waveform of `key` from this process or from an earlier run, or null. */
    @Synchronized
    fun load(key: String): FloatArray? = bars[key] ?: read(key)?.also { bars[key] = it }

    @Synchronized
    fun put(key: String, waveform: FloatArray) {
        bars[key] = waveform
        write(key, waveform)
    }

    /**
     * The file of a waveform holds the waveform with its key around it, so that a clash of
     * two hashed file names cannot pass one song's waveform off as another's.
     */
    private fun encode(key: String, waveform: FloatArray): ByteArray = ByteArrayOutputStream().use { bytes ->
        DataOutputStream(bytes).use { out ->
            out.writeBytes(MAGIC)
            out.writeInt(VERSION)
            val keyBytes = key.toByteArray(Charsets.UTF_8)
            out.writeInt(keyBytes.size)
            out.write(keyBytes)
            out.writeInt(waveform.size)
            for (v in waveform) out.writeFloat(v)
        }
        bytes.toByteArray()
    }

    private fun decode(key: String, bytes: ByteArray): FloatArray? = runCatching {
        DataInputStream(ByteArrayInputStream(bytes)).use { input ->
            val magic = ByteArray(MAGIC.length)
            input.readFully(magic)
            val marked = magic.contentEquals(MAGIC.toByteArray(Charsets.US_ASCII))
            if (!marked || input.readInt() != VERSION) return null
            val keyBytes = ByteArray(input.readInt().coerceIn(0, 4096))
            input.readFully(keyBytes)
            if (keyBytes.toString(Charsets.UTF_8) != key) return null
            val count = input.readInt()
            if (count !in 1..8192) return null
            FloatArray(count) { input.readFloat() }
        }
    }.getOrNull()

    private fun read(key: String): FloatArray? {
        val file = store?.let { File(it, "${fileName(key)}.$EXTENSION") } ?: return null
        if (!file.isFile) return null
        val bytes = runCatching { file.readBytes() }.getOrNull() ?: return null
        return decode(key, bytes)
    }

    private fun write(key: String, waveform: FloatArray) {
        val dir = store ?: return
        // Written beside the others and renamed over, so that a file is either whole or not there.
        runCatching {
            dir.mkdirs()
            val file = File(dir, "${fileName(key)}.$EXTENSION")
            val temp = File.createTempFile(file.name, ".tmp", dir)
            try {
                temp.writeBytes(encode(key, waveform))
                if (!temp.renameTo(file)) temp.delete()
            } catch (err: Throwable) {
                temp.delete()
            }
        }
    }

    companion object {
        private const val MAGIC = "MBPW"
        /**
         * Bumped when the layout of a file changes, so that the files of an older app are not
         * read. The count of bars is in the file: this app keeps 140 of them, the Windows
         * client 1024, in files of the same layout.
         */
        private const val VERSION = 1
        private const val EXTENSION = "wave"
        private const val HEX = "0123456789abcdef"

        /** The name of the file of `key` in the store: a hash, as a key has slashes and colons. */
        internal fun fileName(key: String): String {
            val digest = MessageDigest.getInstance("SHA-256").digest(key.toByteArray(Charsets.UTF_8))
            val name = StringBuilder()
            for (i in 0 until 16) {
                name.append(HEX[(digest[i].toInt() shr 4) and 15]).append(HEX[digest[i].toInt() and 15])
            }
            return name.toString()
        }
    }
}

fun syntheticPeaks(seed: String, bars: Int = 160): FloatArray {
    var h = 2166136261L.toInt()
    for (ch in seed) {
        h = h xor ch.code
        h *= 16777619
    }
    val peaks = FloatArray(bars)
    for (i in 0 until bars) {
        h = h xor (h shl 13)
        h = h xor (h ushr 17)
        h = h xor (h shl 5)
        val r = (h.toUInt().toDouble()) / 4294967295.0
        val t = i.toDouble() / bars
        val env = 0.35 + 0.65 * sin(Math.PI * t).pow(0.7)
        peaks[i] = clamp(env * (0.45 + 0.55 * r), 0.08, 1.0).toFloat()
    }
    return peaks
}

fun pickMarkerRow(markers: List<Marker>, time: Double): Int {
    fun clearance(row: Int): Double {
        var best = 8.0
        for (m in markers) {
            if (m.row != row) continue
            val d = kotlin.math.abs(m.time - time)
            if (d < best) best = d
        }
        return best
    }
    return if (clearance(1) > clearance(0)) 1 else 0
}
