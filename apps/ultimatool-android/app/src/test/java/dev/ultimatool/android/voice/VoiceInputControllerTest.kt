package dev.ultimatool.android.voice

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class VoiceInputControllerTest {
    @Test
    fun holdToSpeakStreamsLiveIntoInputFieldTracksRmsAndCommitsFinalText() {
        val liveUpdates = mutableListOf<String>()
        val committed = mutableListOf<String>()
        val sm = VoiceStateMachine(
            onLiveText = { liveUpdates.add(it) },
            onCommitText = { committed.add(it) }
        )

        sm.onStartListening()
        assertTrue(sm.state.value.listening)
        assertTrue(sm.state.value.rmsLevel > 0f)

        sm.onRmsChanged(7.5f)
        assertTrue(sm.state.value.rmsLevel > 0.7f)

        sm.onPartialResult("установи пакет")
        assertEquals("установи пакет", sm.state.value.partialText)
        assertEquals(listOf("установи пакет"), liveUpdates)

        sm.onFinalResult("установи пакет python3")
        assertFalse(sm.state.value.listening)
        assertEquals(0f, sm.state.value.rmsLevel, 0.001f)
        assertEquals(listOf("установи пакет", "установи пакет python3"), liveUpdates)
        assertEquals(listOf("установи пакет python3"), committed)
    }

    @Test
    fun errorAfterPartialFallsBackToPartialTranscript() {
        val committed = mutableListOf<String>()
        val sm = VoiceStateMachine(onCommitText = { committed.add(it) })

        sm.onStartListening()
        sm.onPartialResult("проверь статус гита")
        sm.onError("No match")

        assertFalse(sm.state.value.listening)
        assertEquals(listOf("проверь статус гита"), committed)
    }
}
