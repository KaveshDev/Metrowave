package com.kavesh.metrowave

import com.kavesh.metrowave.bridge.NativeEngine
import com.kavesh.metrowave.model.HomePageData
import com.kavesh.metrowave.model.LikeResultDto
import com.kavesh.metrowave.model.LyricsPayloadDto
import com.kavesh.metrowave.model.YTItem
import com.kavesh.metrowave.ui.components.formatDurationMs
import com.kavesh.metrowave.ui.components.formatDurationSeconds
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ModelsTest {
    @Test
    fun decodesPolymorphicHomePageEnvelopeCleanly() {
        val raw = """
            {
              "ok": true,
              "data": {
                "chips": [{"title":"Energize","params":"p1"}],
                "sections": [
                  {
                    "title": "Quick picks",
                    "items": [
                      {"kind":"song","id":"abc123","title":"Nightcall","artists":[{"name":"Kavinsky"}],"duration":258},
                      {"kind":"album","id":"alb1","title":"OutRun","artists":[{"name":"Kavinsky"}]}
                    ]
                  }
                ]
              }
            }
        """.trimIndent()
        val parsed = NativeEngine.unwrap<HomePageData>(raw).getOrThrow()
        assertEquals(1, parsed.chips.size)
        assertEquals("Energize", parsed.chips[0].title)
        assertEquals(2, parsed.sections[0].items.size)
        assertTrue(parsed.sections[0].items[0] is YTItem.Song)
        assertTrue(parsed.sections[0].items[1] is YTItem.Album)
    }

    @Test
    fun unwrapNullableHandlesMissingLyricsWithoutError() {
        val okEmpty = """{"ok":true}"""
        val lyr = NativeEngine.unwrapNullable<LyricsPayloadDto>(okEmpty).getOrThrow()
        assertNull(lyr)
    }

    @Test
    fun unwrapPropagatesRustErrorCleanly() {
        val errJson = """{"ok":false,"error":"HTTP 400"}"""
        val res = NativeEngine.unwrap<LikeResultDto>(errJson)
        assertTrue(res.isFailure)
        assertEquals("HTTP 400", res.exceptionOrNull()?.message)
    }

    @Test
    fun durationFormattingIsClean() {
        assertEquals("4:18", formatDurationSeconds(258))
        assertEquals("1:01:05", formatDurationMs(3665_000))
    }
}
