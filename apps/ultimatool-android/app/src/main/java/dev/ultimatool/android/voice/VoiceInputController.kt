package dev.ultimatool.android.voice

import android.content.Context
import android.content.Intent
import android.os.Bundle
import android.speech.RecognitionListener
import android.speech.RecognizerIntent
import android.speech.SpeechRecognizer
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import java.util.Locale

data class VoiceInputState(
    val listening: Boolean = false,
    val partialText: String = "",
    val rmsLevel: Float = 0f, // normalized 0f..1f for Telegram-style mic ripple animation
    val error: String? = null
)

/**
 * Pure-Kotlin state machine for Hold-to-Speak Speech-to-Text (`journal#3173`):
 * streams partial transcripts live into the composer input field, tracks normalized
 * RMS amplitude for Telegram-style button ripples, and commits final text on release.
 */
class VoiceStateMachine(
    private val onLiveText: (String) -> Unit = {},
    private val onCommitText: (String) -> Unit
) {
    private val _state = MutableStateFlow(VoiceInputState())
    val state: StateFlow<VoiceInputState> = _state.asStateFlow()

    fun onStartListening() {
        _state.value = VoiceInputState(listening = true, partialText = "", rmsLevel = 0.25f, error = null)
    }

    fun onRmsChanged(rmsdB: Float) {
        if (!_state.value.listening) return
        // Android SpeechRecognizer rmsdB typically ranges from -2f (silence) to 10f (loud speech)
        val normalized = ((rmsdB + 2f) / 12f).coerceIn(0.1f, 1f)
        _state.value = _state.value.copy(rmsLevel = normalized)
    }

    fun onPartialResult(text: String) {
        val trimmed = text.trim()
        if (trimmed.isNotEmpty()) {
            _state.value = _state.value.copy(partialText = trimmed, error = null)
            onLiveText(trimmed)
        }
    }

    fun onFinalResult(text: String) {
        val committed = text.trim().ifEmpty { _state.value.partialText.trim() }
        _state.value = VoiceInputState(listening = false, partialText = "", rmsLevel = 0f, error = null)
        if (committed.isNotEmpty()) {
            onLiveText(committed)
            onCommitText(committed)
        }
    }

    fun onReleasedWithoutFinal() {
        val fallback = _state.value.partialText.trim()
        _state.value = _state.value.copy(listening = false, rmsLevel = 0f)
        if (fallback.isNotEmpty()) {
            _state.value = VoiceInputState(listening = false, partialText = "", rmsLevel = 0f, error = null)
            onLiveText(fallback)
            onCommitText(fallback)
        }
    }

    fun onError(message: String) {
        val fallback = _state.value.partialText.trim()
        _state.value = VoiceInputState(
            listening = false,
            partialText = "",
            rmsLevel = 0f,
            error = if (fallback.isEmpty()) message else null
        )
        if (fallback.isNotEmpty()) {
            onLiveText(fallback)
            onCommitText(fallback)
        }
    }
}

/**
 * Wraps native Android [SpeechRecognizer] (Google / on-device STT) for Telegram-style
 * Hold-to-Speak voice input with live amplitude animation and live-in-input transcription.
 */
class VoiceInputController(
    private val context: Context,
    onLiveText: (String) -> Unit = {},
    onCommitText: (String) -> Unit
) {
    val machine = VoiceStateMachine(onLiveText = onLiveText, onCommitText = onCommitText)
    val state: StateFlow<VoiceInputState> = machine.state

    private var recognizer: SpeechRecognizer? = null
    private var readyForSpeech: Boolean = false
    private var pressStartMs: Long = 0L

    fun isAvailable(): Boolean = SpeechRecognizer.isRecognitionAvailable(context)

    fun startHoldToSpeak(languageTag: String = "auto") {
        if (!isAvailable()) {
            machine.onError("Speech recognition service unavailable on this device")
            return
        }
        destroyRecognizer()
        readyForSpeech = false
        pressStartMs = System.currentTimeMillis()
        val sr = SpeechRecognizer.createSpeechRecognizer(context)
        sr.setRecognitionListener(object : RecognitionListener {
            override fun onReadyForSpeech(params: Bundle?) {
                readyForSpeech = true
            }
            override fun onBeginningOfSpeech() {}
            override fun onRmsChanged(rmsdB: Float) {
                machine.onRmsChanged(rmsdB)
            }
            override fun onBufferReceived(buffer: ByteArray?) {}
            override fun onEndOfSpeech() {}
            override fun onError(error: Int) {
                val heldMs = System.currentTimeMillis() - pressStartMs
                val msg = when (error) {
                    SpeechRecognizer.ERROR_NO_MATCH -> "No speech detected — hold mic while speaking"
                    SpeechRecognizer.ERROR_CLIENT -> if (heldMs < 400L) "Hold mic button while speaking" else "Speech recognizer cancelled"
                    SpeechRecognizer.ERROR_AUDIO -> "Audio recording error"
                    SpeechRecognizer.ERROR_NETWORK, SpeechRecognizer.ERROR_NETWORK_TIMEOUT -> "STT network error"
                    SpeechRecognizer.ERROR_INSUFFICIENT_PERMISSIONS -> "Microphone permission required"
                    else -> "Speech recognition error ($error)"
                }
                machine.onError(msg)
            }

            override fun onResults(results: Bundle?) {
                val matches = results?.getStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION)
                machine.onFinalResult(matches?.firstOrNull().orEmpty())
            }

            override fun onPartialResults(partialResults: Bundle?) {
                val matches = partialResults?.getStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION)
                machine.onPartialResult(matches?.firstOrNull().orEmpty())
            }

            override fun onEvent(eventType: Int, params: Bundle?) {}
        })
        recognizer = sr
        val intent = Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH).apply {
            putExtra(RecognizerIntent.EXTRA_LANGUAGE_MODEL, RecognizerIntent.LANGUAGE_MODEL_FREE_FORM)
            putExtra(RecognizerIntent.EXTRA_PARTIAL_RESULTS, true)
            putExtra(RecognizerIntent.EXTRA_MAX_RESULTS, 1)
            val lang = if (languageTag == "auto" || languageTag.isBlank()) {
                Locale.getDefault().toLanguageTag()
            } else {
                languageTag
            }
            putExtra(RecognizerIntent.EXTRA_LANGUAGE, lang)
        }
        machine.onStartListening()
        sr.startListening(intent)
    }

    fun releaseHoldToSpeak() {
        val heldMs = System.currentTimeMillis() - pressStartMs
        if (!readyForSpeech && heldMs < 350L) {
            runCatching { recognizer?.cancel() }
            machine.onError("Hold mic button while speaking")
            return
        }
        runCatching { recognizer?.stopListening() }
    }

    fun destroyRecognizer() {
        runCatching { recognizer?.destroy() }
        recognizer = null
    }
}
