package com.donoy.mybandpractice.v2

import org.junit.Assert.assertEquals
import org.junit.Test

class ChordSymbolsTest {
    @Test
    fun aChordIsTransposedByEveryNoteInItsName() {
        assertEquals("G#m7", transposeChord("F#m7", 2))
        assertEquals("C", transposeChord("B", 1))
        assertEquals("A/C#", transposeChord("G/B", 2))
        assertEquals("Cmaj7/G", transposeChord("Bbmaj7/F", 2))
        assertEquals("D", transposeChord("Db", 1))
        // what says nothing to shift is left as it is
        assertEquals("Db", transposeChord("Db", 0))
        assertEquals("N.C.", transposeChord("N.C.", 3))
    }

    @Test
    fun theRoleOfAChordFollowsTheKey() {
        assertEquals(ROLE_TONIC, analyzeChordHarmonics("Cmaj7", "C").harmonicRole)
        assertEquals("I", analyzeChordHarmonics("Cmaj7", "C").roman)
        assertEquals("ii", analyzeChordHarmonics("Dm7", "C").roman)
        assertEquals(ROLE_DOMINANT, analyzeChordHarmonics("G7", "C").harmonicRole)
        assertEquals("V7", analyzeChordHarmonics("G7", "C").roman)
        assertEquals("i", analyzeChordHarmonics("Cm7", "Cm").roman)
        // the same chord a whole tone up, in the key a whole tone up
        assertEquals(ROLE_DOMINANT, analyzeChordHarmonics(transposeChord("G7", 2), "D").harmonicRole)
    }
}
