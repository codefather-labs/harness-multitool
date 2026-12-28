package dev.ultimatool.android.linux

enum class ExtraKey(val label: String, val sequence: String? = null, val isModifier: Boolean = false) {
    // Row 1: core editing & control
    ENTER("ENTER", "\r"),
    BACKSPACE("⌫", "\u007F"),
    SPACE("SPC", " "),
    CTRL_C("^C", "\u0003"),
    CTRL_D("^D", "\u0004"),
    ESC("ESC", "\u001B"),
    TAB("TAB", "\t"),

    // Row 2: arrows, modifiers & shell symbols
    LEFT("←", "\u001B[D"),
    DOWN("↓", "\u001B[B"),
    UP("↑", "\u001B[A"),
    RIGHT("→", "\u001B[C"),
    HOME("HOME", "\u001B[H"),
    END("END", "\u001B[F"),
    CTRL("CTRL", isModifier = true),
    ALT("ALT", isModifier = true),
    DASH("-", "-"),
    SLASH("/", "/"),
    PIPE("|", "|"),
    TILDE("~", "~"),
    UNDERSCORE("_", "_"),
    EQUALS("=", "="),
    AMP("&", "&"),
    DOLLAR("$", "$"),
    QUOTE("\"", "\"")
}

object ExtraKeysEncoder {
    val PRIMARY_ROW: List<ExtraKey> = listOf(
        ExtraKey.ENTER,
        ExtraKey.BACKSPACE,
        ExtraKey.SPACE,
        ExtraKey.CTRL_C,
        ExtraKey.CTRL_D,
        ExtraKey.ESC,
        ExtraKey.TAB
    )

    val SECONDARY_ROW: List<ExtraKey> = listOf(
        ExtraKey.LEFT,
        ExtraKey.DOWN,
        ExtraKey.UP,
        ExtraKey.RIGHT,
        ExtraKey.HOME,
        ExtraKey.END,
        ExtraKey.CTRL,
        ExtraKey.ALT,
        ExtraKey.DASH,
        ExtraKey.SLASH,
        ExtraKey.PIPE,
        ExtraKey.TILDE,
        ExtraKey.UNDERSCORE,
        ExtraKey.EQUALS,
        ExtraKey.AMP,
        ExtraKey.DOLLAR,
        ExtraKey.QUOTE
    )

    fun encodeKey(key: ExtraKey, ctrlActive: Boolean = false, altActive: Boolean = false): String {
        val seq = key.sequence ?: return ""
        val isControlSeq = key == ExtraKey.ESC ||
            key == ExtraKey.ENTER ||
            key == ExtraKey.BACKSPACE ||
            key == ExtraKey.CTRL_C ||
            key == ExtraKey.CTRL_D
        return if (altActive && !isControlSeq) {
            "\u001B$seq"
        } else if (ctrlActive && !isControlSeq && seq.length == 1) {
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
