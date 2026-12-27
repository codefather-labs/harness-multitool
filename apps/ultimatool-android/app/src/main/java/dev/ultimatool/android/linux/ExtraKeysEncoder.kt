package dev.ultimatool.android.linux

enum class ExtraKey(val label: String, val sequence: String? = null, val isModifier: Boolean = false) {
    ESC("ESC", "\u001B"),
    TAB("TAB", "\t"),
    CTRL("CTRL", isModifier = true),
    ALT("ALT", isModifier = true),
    DASH("-", "-"),
    SLASH("/", "/"),
    PIPE("|", "|"),
    LEFT("←", "\u001B[D"),
    DOWN("↓", "\u001B[B"),
    UP("↑", "\u001B[A"),
    RIGHT("→", "\u001B[C")
}

object ExtraKeysEncoder {
    fun encodeKey(key: ExtraKey, ctrlActive: Boolean = false, altActive: Boolean = false): String {
        val seq = key.sequence ?: return ""
        return if (altActive && key != ExtraKey.ESC) {
            "\u001B$seq"
        } else if (ctrlActive && seq.length == 1) {
            encodeModifiedChar(seq[0], ctrl = true, alt = false)
        } else {
            seq
        }
    }

    fun encodeModifiedChar(ch: Char, ctrl: Boolean, alt: Boolean): String {
        val base = if (ctrl) {
            when (ch) {
                in 'a'..'z' -> (ch.code - 'a'.code + 1).toChar().toString()
                in 'A'..'Z' -> (ch.code - 'A'.code + 1).toChar().toString()
                '@' -> "\u0000"
                '[' -> "\u001B"
                '\\' -> "\u001C"
                ']' -> "\u001D"
                '^' -> "\u001E"
                '_' -> "\u001F"
                else -> ch.toString()
            }
        } else {
            ch.toString()
        }
        return if (alt) "\u001B$base" else base
    }
}
