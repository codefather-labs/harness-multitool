package dev.ultimatool.android.linux

import org.junit.Assert.assertEquals
import org.junit.Test

class ExtraKeysEncoderTest {
    @Test
    fun encodesCoreNavigationAndEditingKeys() {
        assertEquals("\r", ExtraKeysEncoder.encodeKey(ExtraKey.ENTER))
        assertEquals("\u007F", ExtraKeysEncoder.encodeKey(ExtraKey.BACKSPACE))
        assertEquals(" ", ExtraKeysEncoder.encodeKey(ExtraKey.SPACE))
        assertEquals("\u0003", ExtraKeysEncoder.encodeKey(ExtraKey.CTRL_C))
        assertEquals("\u0004", ExtraKeysEncoder.encodeKey(ExtraKey.CTRL_D))
        assertEquals("\u001B[A", ExtraKeysEncoder.encodeKey(ExtraKey.UP))
        assertEquals("\u001B[H", ExtraKeysEncoder.encodeKey(ExtraKey.HOME))
        assertEquals("\u001B[F", ExtraKeysEncoder.encodeKey(ExtraKey.END))
        assertEquals("\u001B/", ExtraKeysEncoder.encodeKey(ExtraKey.SLASH, altActive = true))
        assertEquals("\u001F", ExtraKeysEncoder.encodeKey(ExtraKey.UNDERSCORE, ctrlActive = true))
    }
}
