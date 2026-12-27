package dev.ultimatool.android.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

/**
 * Renders the signature Ultimatool v2 engineering blueprint dot grid over any workspace surface.
 */
fun Modifier.engineeringDotGrid(
    darkTheme: Boolean,
    enabled: Boolean = true,
    spacingDp: Dp = 20.dp
): Modifier = if (!enabled) this else this.drawBehind {
    val step = spacingDp.toPx()
    if (step <= 1f) return@drawBehind
    val dotColor = if (darkTheme) Color(0x2864748B) else Color(0x3894A3B8)
    val radius = 1.dp.toPx()
    var x = step / 2f
    while (x < size.width) {
        var y = step / 2f
        while (y < size.height) {
            drawCircle(color = dotColor, radius = radius, center = Offset(x, y))
            y += step
        }
        x += step
    }
}

/**
 * Geometric Ultimatool node/spark emblem matching desktop v2 (`docs/design/desktop-v2/`).
 */
@Composable
fun UltimatoolLogoMark(
    modifier: Modifier = Modifier,
    size: Dp = 28.dp
) {
    Box(
        modifier = modifier
            .size(size)
            .clip(RoundedCornerShape(8.dp))
            .background(Color(0xFF1E2238))
            .border(1.dp, UltimatoolColors.IndigoAccent.copy(alpha = 0.55f), RoundedCornerShape(8.dp)),
        contentAlignment = Alignment.Center
    ) {
        Canvas(modifier = Modifier.size(size * 0.65f)) {
            val c = Offset(this.size.width / 2f, this.size.height / 2f)
            val r = this.size.minDimension * 0.36f
            drawCircle(
                color = UltimatoolColors.IndigoSoft,
                radius = r,
                center = c,
                style = Stroke(width = 1.6.dp.toPx())
            )
            drawCircle(
                color = Color.White,
                radius = r * 0.34f,
                center = c
            )
            val nodes = listOf(
                Offset(c.x, c.y - r),
                Offset(c.x + r, c.y),
                Offset(c.x, c.y + r),
                Offset(c.x - r, c.y)
            )
            nodes.forEach { pt ->
                drawCircle(color = UltimatoolColors.IndigoAccent, radius = 2.dp.toPx(), center = pt)
            }
        }
    }
}

@Composable
fun StatusPill(
    text: String,
    dotColor: Color,
    modifier: Modifier = Modifier
) {
    Row(
        modifier = modifier
            .clip(RoundedCornerShape(999.dp))
            .background(MaterialTheme.colorScheme.surfaceVariant)
            .border(1.dp, MaterialTheme.colorScheme.outline, RoundedCornerShape(999.dp))
            .padding(horizontal = 8.dp, vertical = 3.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(5.dp)
    ) {
        Box(
            modifier = Modifier
                .size(6.dp)
                .clip(CircleShape)
                .background(dotColor)
        )
        Text(
            text = text,
            fontSize = 11.sp,
            fontFamily = FontFamily.Monospace,
            fontWeight = FontWeight.Medium,
            color = MaterialTheme.colorScheme.onSurface
        )
    }
}
