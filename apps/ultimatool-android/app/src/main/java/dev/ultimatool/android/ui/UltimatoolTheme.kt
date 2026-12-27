package dev.ultimatool.android.ui

import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color

object UltimatoolColors {
    val ObsidianBg = Color(0xFF0D0F12)
    val ObsidianSurface = Color(0xFF12151A)
    val ObsidianCard = Color(0xFF161A21)
    val ObsidianBorder = Color(0xFF242933)
    val IndigoAccent = Color(0xFF6366F1)
    val IndigoSoft = Color(0xFF818CF8)
    val EmeraldOk = Color(0xFF34D399)
    val RoseError = Color(0xFFF87171)

    val LightBg = Color(0xFFF8F9FB)
    val LightSurface = Color(0xFFF1F3F6)
    val LightCard = Color(0xFFFFFFFF)
    val LightBorder = Color(0xFFE2E6EE)
    val LightAccent = Color(0xFF4F46E5)
}

private val DarkScheme = darkColorScheme(
    primary = UltimatoolColors.IndigoAccent,
    onPrimary = Color.White,
    secondary = UltimatoolColors.EmeraldOk,
    background = UltimatoolColors.ObsidianBg,
    surface = UltimatoolColors.ObsidianSurface,
    surfaceVariant = UltimatoolColors.ObsidianCard,
    onBackground = Color(0xFFE2E8F0),
    onSurface = Color(0xFFE2E8F0),
    onSurfaceVariant = Color(0xFF94A3B8),
    outline = UltimatoolColors.ObsidianBorder,
    error = UltimatoolColors.RoseError
)

private val LightScheme = lightColorScheme(
    primary = UltimatoolColors.LightAccent,
    onPrimary = Color.White,
    secondary = Color(0xFF059669),
    background = UltimatoolColors.LightBg,
    surface = UltimatoolColors.LightSurface,
    surfaceVariant = UltimatoolColors.LightCard,
    onBackground = Color(0xFF0F172A),
    onSurface = Color(0xFF0F172A),
    onSurfaceVariant = Color(0xFF475569),
    outline = UltimatoolColors.LightBorder,
    error = Color(0xFFDC2626)
)

@Composable
fun UltimatoolTheme(
    darkTheme: Boolean,
    content: @Composable () -> Unit
) {
    MaterialTheme(
        colorScheme = if (darkTheme) DarkScheme else LightScheme,
        content = content
    )
}
