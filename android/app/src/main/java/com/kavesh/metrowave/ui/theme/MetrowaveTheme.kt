package com.kavesh.metrowave.ui.theme

import androidx.compose.material3.ColorScheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import com.kavesh.metrowave.model.SchemeDto

fun SchemeDto.toComposeColorScheme(): ColorScheme {
    fun c(argb: Long): Color = Color(argb.toInt())
    return if (isDark) {
        darkColorScheme(
            primary = c(primary),
            onPrimary = c(onPrimary),
            primaryContainer = c(primaryContainer),
            onPrimaryContainer = c(onPrimaryContainer),
            inversePrimary = c(inversePrimary),
            secondary = c(secondary),
            onSecondary = c(onSecondary),
            secondaryContainer = c(secondaryContainer),
            onSecondaryContainer = c(onSecondaryContainer),
            tertiary = c(tertiary),
            onTertiary = c(onTertiary),
            tertiaryContainer = c(tertiaryContainer),
            onTertiaryContainer = c(onTertiaryContainer),
            background = c(background),
            onBackground = c(onBackground),
            surface = c(surface),
            onSurface = c(onSurface),
            surfaceVariant = c(surfaceVariant),
            onSurfaceVariant = c(onSurfaceVariant),
            surfaceContainerLowest = c(surfaceContainerLowest),
            surfaceContainerLow = c(surfaceContainerLow),
            surfaceContainer = c(surfaceContainer),
            surfaceContainerHigh = c(surfaceContainerHigh),
            surfaceContainerHighest = c(surfaceContainerHighest),
            outline = c(outline),
            outlineVariant = c(outlineVariant),
            error = c(error),
            onError = c(onError),
        )
    } else {
        lightColorScheme(
            primary = c(primary),
            onPrimary = c(onPrimary),
            primaryContainer = c(primaryContainer),
            onPrimaryContainer = c(onPrimaryContainer),
            inversePrimary = c(inversePrimary),
            secondary = c(secondary),
            onSecondary = c(onSecondary),
            secondaryContainer = c(secondaryContainer),
            onSecondaryContainer = c(onSecondaryContainer),
            tertiary = c(tertiary),
            onTertiary = c(onTertiary),
            tertiaryContainer = c(tertiaryContainer),
            onTertiaryContainer = c(onTertiaryContainer),
            background = c(background),
            onBackground = c(onBackground),
            surface = c(surface),
            onSurface = c(onSurface),
            surfaceVariant = c(surfaceVariant),
            onSurfaceVariant = c(onSurfaceVariant),
            surfaceContainerLowest = c(surfaceContainerLowest),
            surfaceContainerLow = c(surfaceContainerLow),
            surfaceContainer = c(surfaceContainer),
            surfaceContainerHigh = c(surfaceContainerHigh),
            surfaceContainerHighest = c(surfaceContainerHighest),
            outline = c(outline),
            outlineVariant = c(outlineVariant),
            error = c(error),
            onError = c(onError),
        )
    }
}

@Composable
fun MetrowaveTheme(
    scheme: SchemeDto,
    content: @Composable () -> Unit,
) {
    MaterialTheme(
        colorScheme = scheme.toComposeColorScheme(),
        typography = Typography(),
        content = content,
    )
}
