package com.donoy.mybandpractice.v2

import org.junit.Assert.assertEquals
import org.junit.Test

class LyricsBlocksTest {
    @Test
    fun parsesTheSharedMarkdownLyricFormat() {
        // The byte order mark, the front matter and the line ends of a file written on Windows.
        val blocks = parseLyricsBlocks(
            "\uFEFF---\r\ntitle: Test\r\n---\r\n# Test\r\n*Band*\r\n[Verse]\r\n一行目\r\n二行目\r\n\r\n[Outro]\r\nLast line",
        )
        assertEquals(
            listOf(
                LyricsBlock.Heading("Test"),
                LyricsBlock.Artist("Band"),
                LyricsBlock.Section("[Verse]"),
                LyricsBlock.Stanza(listOf("一行目", "二行目")),
                LyricsBlock.Section("[Outro]"),
                LyricsBlock.Stanza(listOf("Last line")),
            ),
            blocks,
        )
    }

    @Test
    fun aFileWithoutFrontMatterIsReadFromItsFirstLine() {
        assertEquals(
            listOf(LyricsBlock.Heading("Intro"), LyricsBlock.Stanza(listOf("a", "  b"))),
            parseLyricsBlocks("### Intro\na\n  b  \n"),
        )
        assertEquals(emptyList<LyricsBlock>(), parseLyricsBlocks("\n  \n"))
    }

    @Test
    fun aLineIsNotAHeadingAnArtistOrASectionUnlessWhole() {
        assertEquals(
            listOf(
                LyricsBlock.Stanza(listOf("Sing *loud* now")),
                LyricsBlock.Stanza(listOf("[not a section] no")),
                LyricsBlock.Stanza(listOf("#### four is too many")),
            ),
            parseLyricsBlocks("Sing *loud* now\n\n[not a section] no\n\n#### four is too many"),
        )
    }
}
