package com.example.vietsage_khachsan.ui.theme

import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Typography
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.sp

val VietSageTeal = Color(0xFF0F766E)
val VietSageTealDark = Color(0xFF115E59)
val VietSageTealContainer = Color(0xFFCCFBF1)
val VietSageOnTealContainer = Color(0xFF134E4A)

val VietSageBackground = Color(0xFFF8FAFC)
val VietSageSurface = Color(0xFFFFFFFF)
val VietSageSurfaceVariant = Color(0xFFF1F5F9)

val VietSageTextPrimary = Color(0xFF0F172A)
val VietSageTextSecondary = Color(0xFF475569)
val VietSageOutline = Color(0xFFCBD5E1)
val VietSageOutlineVariant = Color(0xFFE2E8F0)

val VietSageError = Color(0xFFDC2626)
val VietSageErrorContainer = Color(0xFFFEE2E2)
val VietSageOnErrorContainer = Color(0xFF991B1B)

val VietSageAmber = Color(0xFFD97706)
val VietSageAmberContainer = Color(0xFFFEF3C7)
val VietSageOnAmberContainer = Color(0xFF92400E)

val VietSageSuccess = Color(0xFF16A34A)
val VietSageSuccessContainer = Color(0xFFDCFCE7)

private val VietSageLightColorScheme = lightColorScheme(
    primary = VietSageTeal,
    onPrimary = Color.White,
    primaryContainer = VietSageTealContainer,
    onPrimaryContainer = VietSageOnTealContainer,
    secondary = VietSageAmber,
    onSecondary = Color.White,
    secondaryContainer = VietSageAmberContainer,
    onSecondaryContainer = VietSageOnAmberContainer,
    tertiary = VietSageTealDark,
    onTertiary = Color.White,
    background = VietSageBackground,
    onBackground = VietSageTextPrimary,
    surface = VietSageSurface,
    onSurface = VietSageTextPrimary,
    surfaceVariant = VietSageSurfaceVariant,
    onSurfaceVariant = VietSageTextSecondary,
    outline = VietSageOutline,
    outlineVariant = VietSageOutlineVariant,
    error = VietSageError,
    onError = Color.White,
    errorContainer = VietSageErrorContainer,
    onErrorContainer = VietSageOnErrorContainer,
)

private val VietSageTypography = Typography(
    headlineSmall = TextStyle(
        fontSize = 22.sp,
        lineHeight = 28.sp,
        fontWeight = FontWeight.SemiBold,
        color = VietSageTextPrimary,
    ),
    titleLarge = TextStyle(
        fontSize = 20.sp,
        lineHeight = 26.sp,
        fontWeight = FontWeight.SemiBold,
        color = VietSageTextPrimary,
    ),
    titleMedium = TextStyle(
        fontSize = 16.sp,
        lineHeight = 22.sp,
        fontWeight = FontWeight.SemiBold,
        color = VietSageTextPrimary,
    ),
    bodyLarge = TextStyle(
        fontSize = 15.sp,
        lineHeight = 22.sp,
        fontWeight = FontWeight.Normal,
        color = VietSageTextPrimary,
    ),
    bodyMedium = TextStyle(
        fontSize = 14.sp,
        lineHeight = 20.sp,
        fontWeight = FontWeight.Normal,
        color = VietSageTextSecondary,
    ),
    labelLarge = TextStyle(
        fontSize = 14.sp,
        lineHeight = 20.sp,
        fontWeight = FontWeight.Medium,
    ),
    labelMedium = TextStyle(
        fontSize = 12.sp,
        lineHeight = 16.sp,
        fontWeight = FontWeight.Medium,
    ),
)

@Composable
fun VietSageTheme(
    content: @Composable () -> Unit,
) {
    MaterialTheme(
        colorScheme = VietSageLightColorScheme,
        typography = VietSageTypography,
        content = content,
    )
}
