package dev.ultimatool.android.voice

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class VoiceInputControllerTest {
    @Test
    fun holdToSpeakStreamsPartialAndCommitsFinalText() {
        val committed = mutableListOf<String>()
        val sm = VoiceStateMachine { committed.add(it) }

        sm.onStartListening()
        assertTrue(sm.state.value.listening)

        sm.onPartialResult("установи пакет")
        assertEquals("установи пакет", sm.state.value.partialText)

        sm.onFinalResult("установи пакет python3")
        assertFalse(sm.state.value.listening)
        assertEquals("", sm.state.value.partialText)
        assertEquals(listOf("установи пакет python3"), committed)
    }

    @Test
    fun errorAfterPartialFallsBackToPartialTranscript() {
        val committed = mutableListOf<String>()
        val sm = VoiceStateMachine { committed.add(it) }

        sm.onStartListening()
        sm.onPartialResult("проверь статус гита")
        sm.onError("No match")

        assertFalse(sm.state.value.listening)
        assertEquals(listOf("проверь статус гита"), committed)
    }
}
