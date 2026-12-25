package com.example.vietsage_khachsan.ui.screens

import android.Manifest
import android.content.pm.PackageManager
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.camera.core.Camera
import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.Preview
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.view.PreviewView
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.Logout
import androidx.compose.material.icons.filled.AccountCircle
import androidx.compose.material.icons.filled.ArrowDropDown
import androidx.compose.material.icons.filled.CameraAlt
import androidx.compose.material.icons.filled.CheckCircle
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.ContentCopy
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.Download
import androidx.compose.material.icons.filled.ErrorOutline
import androidx.compose.material.icons.filled.FlashOff
import androidx.compose.material.icons.filled.FlashOn
import androidx.compose.material.icons.filled.History
import androidx.compose.material.icons.filled.QrCodeScanner
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material.icons.filled.Send
import androidx.compose.material.icons.filled.SystemUpdate
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Badge
import androidx.compose.material3.BadgedBox
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.core.content.ContextCompat
import androidx.lifecycle.compose.LocalLifecycleOwner
import com.example.vietsage_khachsan.BuildConfig
import com.example.vietsage_khachsan.platform.CameraScannerAnalyzer
import com.example.vietsage_khachsan.ui.theme.VietSageAmber
import com.example.vietsage_khachsan.ui.theme.VietSageError
import com.example.vietsage_khachsan.ui.theme.VietSageSuccess
import com.example.vietsage_khachsan.ui.theme.VietSageSuccessContainer
import com.example.vietsage_khachsan.ui.theme.VietSageTeal
import com.example.vietsage_khachsan.viewmodel.AppUiState
import uniffi.vietsage_core.FfiPushResult
import uniffi.vietsage_core.FfiScanRecord
import java.util.concurrent.Executors

@Composable
fun ScanHomeScreen(
    uiState: AppUiState,
    onFrameDetected: (barcodes: List<String>, ocrLines: List<String>) -> Unit,
    onResumeScanning: () -> Unit,
    onRetryPush: (FfiScanRecord) -> Unit,
    onSelectScanRecord: (FfiScanRecord) -> Unit,
    onDeleteScanRecord: (Long) -> Unit,
    onSelectHotel: (String) -> Unit,
    onRefreshIntakeStatus: () -> Unit,
    onExportExcel: () -> Unit,
    onCheckUpdate: () -> Unit,
    onLogout: () -> Unit,
    onShowMessage: (String) -> Unit,
) {
    val context = LocalContext.current
    val clipboardManager = LocalClipboardManager.current

    var hasCameraPermission by remember {
        mutableStateOf(
            ContextCompat.checkSelfPermission(context, Manifest.permission.CAMERA) ==
                PackageManager.PERMISSION_GRANTED
        )
    }

    val permissionLauncher = rememberLauncherForActivityResult(
        contract = ActivityResultContracts.RequestPermission(),
    ) { granted ->
        hasCameraPermission = granted
    }

    LaunchedEffect(Unit) {
        if (!hasCameraPermission) {
            permissionLauncher.launch(Manifest.permission.CAMERA)
        }
    }

    var torchEnabled by remember { mutableStateOf(false) }
    var showHotelMenu by remember { mutableStateOf(false) }
    var showRecentDialog by remember { mutableStateOf(false) }
    var showAccountDialog by remember { mutableStateOf(false) }

    val selectedHotelName = remember(uiState.scanHotels, uiState.selectedHotelId, uiState.account) {
        uiState.scanHotels.firstOrNull { it.id == uiState.selectedHotelId }?.name
            ?: uiState.account?.hotelName?.takeIf { it.isNotBlank() }
            ?: "VietSage Scan"
    }

    Box(
        modifier = Modifier
            .fillMaxSize()
            .background(Color.Black),
    ) {
        if (hasCameraPermission) {
            ScanCameraPreview(
                torchEnabled = torchEnabled,
                isPaused = uiState.isScanPaused,
                onFrameDetected = onFrameDetected,
                modifier = Modifier.fillMaxSize(),
            )
            ScannerViewfinderOverlay(
                modifier = Modifier.fillMaxSize(),
            )
        } else {
            CameraPermissionPrompt(
                onRequestPermission = { permissionLauncher.launch(Manifest.permission.CAMERA) },
                modifier = Modifier.fillMaxSize(),
            )
        }

        // Top HUD
        Column(
            modifier = Modifier
                .align(Alignment.TopCenter)
                .fillMaxWidth()
                .statusBarsPadding()
                .padding(horizontal = 12.dp, vertical = 10.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Surface(
                color = Color(0xCC0F172A),
                shape = RoundedCornerShape(16.dp),
                modifier = Modifier.fillMaxWidth(),
            ) {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(horizontal = 10.dp, vertical = 6.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween,
                ) {
                    // Hotel selector + PC online indicator
                    Box(modifier = Modifier.weight(1f)) {
                        Row(
                            modifier = Modifier
                                .clip(RoundedCornerShape(10.dp))
                                .clickable {
                                    if (uiState.scanHotels.size > 1) {
                                        showHotelMenu = true
                                    } else {
                                        onRefreshIntakeStatus()
                                    }
                                }
                                .padding(horizontal = 6.dp, vertical = 4.dp),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                        ) {
                            Box(
                                modifier = Modifier
                                    .size(10.dp)
                                    .clip(CircleShape)
                                    .background(
                                        if (uiState.intakeStatus.isOnline) VietSageSuccess else VietSageAmber
                                    ),
                            )
                            Column(modifier = Modifier.weight(1f, fill = false)) {
                                Text(
                                    text = selectedHotelName,
                                    style = MaterialTheme.typography.titleMedium,
                                    color = Color.White,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                )
                                Text(
                                    text = if (uiState.intakeStatus.isOnline) {
                                        uiState.intakeStatus.targetLabel ?: "PC lễ tân đang trực tuyến"
                                    } else {
                                        "Chờ PC mở màn hình check-in"
                                    },
                                    style = MaterialTheme.typography.labelMedium,
                                    color = Color(0xFFCBD5E1),
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                )
                            }
                            if (uiState.scanHotels.size > 1) {
                                Icon(
                                    imageVector = Icons.Default.ArrowDropDown,
                                    contentDescription = "Chọn khách sạn",
                                    tint = Color.White,
                                )
                            }
                        }

                        DropdownMenu(
                            expanded = showHotelMenu,
                            onDismissRequest = { showHotelMenu = false },
                        ) {
                            uiState.scanHotels.forEach { hotel ->
                                DropdownMenuItem(
                                    text = {
                                        Text(
                                            text = hotel.name,
                                            fontWeight = if (hotel.id == uiState.selectedHotelId) {
                                                FontWeight.SemiBold
                                            } else {
                                                FontWeight.Normal
                                            },
                                        )
                                    },
                                    onClick = {
                                        showHotelMenu = false
                                        onSelectHotel(hotel.id)
                                    },
                                )
                            }
                        }
                    }

                    Row(verticalAlignment = Alignment.CenterVertically) {
                        IconButton(onClick = { torchEnabled = !torchEnabled }) {
                            Icon(
                                imageVector = if (torchEnabled) Icons.Default.FlashOn else Icons.Default.FlashOff,
                                contentDescription = "Đèn pin",
                                tint = if (torchEnabled) VietSageAmber else Color.White,
                            )
                        }
                        IconButton(onClick = onExportExcel) {
                            Icon(
                                imageVector = Icons.Default.Download,
                                contentDescription = "Xuất Excel",
                                tint = Color.White,
                            )
                        }
                        IconButton(onClick = { showRecentDialog = true }) {
                            BadgedBox(
                                badge = {
                                    if (uiState.recentScans.isNotEmpty()) {
                                        Badge {
                                            Text(
                                                text = uiState.recentScans.size.coerceAtMost(99).toString(),
                                            )
                                        }
                                    }
                                },
                            ) {
                                Icon(
                                    imageVector = Icons.Default.History,
                                    contentDescription = "Lịch sử quét",
                                    tint = Color.White,
                                )
                            }
                        }
                        IconButton(onClick = { showAccountDialog = true }) {
                            Icon(
                                imageVector = Icons.Default.AccountCircle,
                                contentDescription = "Tài khoản",
                                tint = Color.White,
                            )
                        }
                    }
                }
            }
        }

        // Bottom result card or scanning hint
        Box(
            modifier = Modifier
                .align(Alignment.BottomCenter)
                .fillMaxWidth()
                .navigationBarsPadding()
                .padding(12.dp),
        ) {
            val record = uiState.lastScanRecord
            if (record != null) {
                ScanResultCard(
                    record = record,
                    isDuplicate = uiState.lastScanIsDuplicate,
                    isPushing = uiState.isPushingScan,
                    pushResult = uiState.lastPushResult,
                    onRetryPush = { onRetryPush(record) },
                    onCopy = {
                        val summary = buildString {
                            if (record.fullName.isNotBlank()) appendLine("Họ tên: ${record.fullName}")
                            if (record.documentNumber.isNotBlank()) appendLine("Số giấy tờ: ${record.documentNumber}")
                            if (record.dateOfBirth.isNotBlank()) appendLine("Ngày sinh: ${record.dateOfBirth}")
                            if (record.gender.isNotBlank()) appendLine("Giới tính: ${record.gender}")
                            if (record.nationality.isNotBlank()) appendLine("Quốc tịch: ${record.nationality}")
                            if (record.address.isNotBlank()) appendLine("Địa chỉ: ${record.address}")
                        }.trim()
                        clipboardManager.setText(AnnotatedString(summary))
                        onShowMessage("Đã sao chép thông tin giấy tờ")
                    },
                    onScanNext = onResumeScanning,
                )
            } else {
                Surface(
                    color = Color(0xCC0F172A),
                    shape = RoundedCornerShape(16.dp),
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(horizontal = 16.dp, vertical = 14.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(12.dp),
                    ) {
                        Icon(
                            imageVector = Icons.Default.QrCodeScanner,
                            contentDescription = null,
                            tint = Color(0xFF5EEAD4),
                            modifier = Modifier.size(24.dp),
                        )
                        Column(modifier = Modifier.weight(1f)) {
                            Text(
                                text = "Sẵn sàng quét CCCD / Hộ chiếu",
                                style = MaterialTheme.typography.titleMedium,
                                color = Color.White,
                            )
                            Text(
                                text = "Đưa mã QR CCCD hoặc dòng MRZ hộ chiếu vào khung giữa màn hình",
                                style = MaterialTheme.typography.labelMedium,
                                color = Color(0xFFCBD5E1),
                            )
                        }
                        IconButton(onClick = onRefreshIntakeStatus) {
                            Icon(
                                imageVector = Icons.Default.Refresh,
                                contentDescription = "Làm mới trạng thái PC",
                                tint = Color.White,
                            )
                        }
                    }
                }
            }
        }
    }

    if (showRecentDialog) {
        RecentScansDialog(
            records = uiState.recentScans,
            onSelect = { record ->
                showRecentDialog = false
                onSelectScanRecord(record)
            },
            onDelete = onDeleteScanRecord,
            onExportExcel = {
                showRecentDialog = false
                onExportExcel()
            },
            onDismiss = { showRecentDialog = false },
        )
    }

    if (showAccountDialog) {
        AlertDialog(
            onDismissRequest = { showAccountDialog = false },
            title = { Text("Tài khoản quét") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(
                        text = uiState.account?.displayName?.ifBlank { uiState.account.email } ?: "Nhân viên",
                        style = MaterialTheme.typography.titleMedium,
                    )
                    if (!uiState.account?.email.isNullOrBlank()) {
                        Text(
                            text = uiState.account?.email.orEmpty(),
                            style = MaterialTheme.typography.bodyMedium,
                        )
                    }
                    Text(
                        text = "Khách sạn: $selectedHotelName",
                        style = MaterialTheme.typography.bodyMedium,
                    )
                    Text(
                        text = "Phiên bản: ${BuildConfig.VERSION_NAME} (${BuildConfig.VERSION_CODE})",
                        style = MaterialTheme.typography.labelMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    Spacer(modifier = Modifier.height(4.dp))
                    OutlinedButton(
                        onClick = {
                            showAccountDialog = false
                            onCheckUpdate()
                        },
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        Icon(
                            imageVector = Icons.Default.SystemUpdate,
                            contentDescription = null,
                            modifier = Modifier.size(18.dp),
                        )
                        Spacer(modifier = Modifier.width(8.dp))
                        Text("Kiểm tra cập nhật")
                    }
                }
            },
            confirmButton = {
                Button(
                    onClick = {
                        showAccountDialog = false
                        onLogout()
                    },
                ) {
                    Icon(
                        imageVector = Icons.AutoMirrored.Filled.Logout,
                        contentDescription = null,
                        modifier = Modifier.size(18.dp),
                    )
                    Spacer(modifier = Modifier.width(6.dp))
                    Text("Đăng xuất")
                }
            },
            dismissButton = {
                TextButton(onClick = { showAccountDialog = false }) {
                    Text("Thoát")
                }
            },
        )
    }
}

@Composable
private fun ScanCameraPreview(
    torchEnabled: Boolean,
    isPaused: Boolean,
    onFrameDetected: (barcodes: List<String>, ocrLines: List<String>) -> Unit,
    modifier: Modifier = Modifier,
) {
    val context = LocalContext.current
    val lifecycleOwner = LocalLifecycleOwner.current
    val previewView = remember {
        PreviewView(context).apply {
            scaleType = PreviewView.ScaleType.FILL_CENTER
        }
    }
    var boundCamera by remember { mutableStateOf<Camera?>(null) }
    val pausedState = remember { mutableStateOf(isPaused) }
    pausedState.value = isPaused

    LaunchedEffect(torchEnabled, boundCamera) {
        runCatching {
            boundCamera?.cameraControl?.enableTorch(torchEnabled)
        }
    }

    DisposableEffect(lifecycleOwner) {
        val executor = Executors.newSingleThreadExecutor()
        val analyzer = CameraScannerAnalyzer(
            throttleMs = 350L,
            enableBarcode = true,
            enableOcr = true,
            onResult = { frame ->
                if (!pausedState.value) {
                    onFrameDetected(frame.barcodes, frame.ocrLines)
                }
            },
        )
        val cameraProviderFuture = ProcessCameraProvider.getInstance(context)
        val listener = Runnable {
            val cameraProvider = runCatching { cameraProviderFuture.get() }.getOrNull() ?: return@Runnable
            val preview = Preview.Builder().build().also {
                it.surfaceProvider = previewView.surfaceProvider
            }
            val imageAnalysis = ImageAnalysis.Builder()
                .setBackpressureStrategy(ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST)
                .build()
                .also {
                    it.setAnalyzer(executor, analyzer)
                }
            runCatching {
                cameraProvider.unbindAll()
                boundCamera = cameraProvider.bindToLifecycle(
                    lifecycleOwner,
                    CameraSelector.DEFAULT_BACK_CAMERA,
                    preview,
                    imageAnalysis,
                )
            }
        }
        cameraProviderFuture.addListener(listener, ContextCompat.getMainExecutor(context))

        onDispose {
            runCatching {
                cameraProviderFuture.get().unbindAll()
            }
            analyzer.close()
            executor.shutdown()
        }
    }

    AndroidView(
        factory = { previewView },
        modifier = modifier,
    )
}

@Composable
private fun ScannerViewfinderOverlay(modifier: Modifier = Modifier) {
    Canvas(modifier = modifier) {
        val boxWidth = size.width * 0.82f
        val boxHeight = (boxWidth * 0.64f).coerceAtMost(size.height * 0.36f)
        val left = (size.width - boxWidth) / 2f
        val top = (size.height - boxHeight) / 2f - size.height * 0.05f
        val cornerRadius = 18.dp.toPx()

        with(drawContext.canvas.nativeCanvas) {
            val checkPoint = saveLayer(null, null)
            drawRect(color = Color(0x73000000))
            drawRoundRect(
                color = Color.Transparent,
                topLeft = Offset(left, top),
                size = Size(boxWidth, boxHeight),
                cornerRadius = CornerRadius(cornerRadius, cornerRadius),
                blendMode = BlendMode.Clear,
            )
            restoreToCount(checkPoint)
        }

        drawRoundRect(
            color = Color(0x88FFFFFF),
            topLeft = Offset(left, top),
            size = Size(boxWidth, boxHeight),
            cornerRadius = CornerRadius(cornerRadius, cornerRadius),
            style = Stroke(width = 1.5.dp.toPx()),
        )

        val bracketLen = 28.dp.toPx()
        val strokeWidth = 4.dp.toPx()
        val bracketColor = Color(0xFF2DD4BF)

        // Top-left
        drawLine(bracketColor, Offset(left, top + bracketLen), Offset(left, top), strokeWidth, StrokeCap.Round)
        drawLine(bracketColor, Offset(left, top), Offset(left + bracketLen, top), strokeWidth, StrokeCap.Round)
        // Top-right
        drawLine(bracketColor, Offset(left + boxWidth - bracketLen, top), Offset(left + boxWidth, top), strokeWidth, StrokeCap.Round)
        drawLine(bracketColor, Offset(left + boxWidth, top), Offset(left + boxWidth, top + bracketLen), strokeWidth, StrokeCap.Round)
        // Bottom-left
        drawLine(bracketColor, Offset(left, top + boxHeight - bracketLen), Offset(left, top + boxHeight), strokeWidth, StrokeCap.Round)
        drawLine(bracketColor, Offset(left, top + boxHeight), Offset(left + bracketLen, top + boxHeight), strokeWidth, StrokeCap.Round)
        // Bottom-right
        drawLine(bracketColor, Offset(left + boxWidth - bracketLen, top + boxHeight), Offset(left + boxWidth, top + boxHeight), strokeWidth, StrokeCap.Round)
        drawLine(bracketColor, Offset(left + boxWidth, top + boxHeight - bracketLen), Offset(left + boxWidth, top + boxHeight), strokeWidth, StrokeCap.Round)
    }
}

@Composable
private fun CameraPermissionPrompt(
    onRequestPermission: () -> Unit,
    modifier: Modifier = Modifier,
) {
    Box(
        modifier = modifier
            .background(MaterialTheme.colorScheme.background)
            .padding(24.dp),
        contentAlignment = Alignment.Center,
    ) {
        Card(
            shape = RoundedCornerShape(20.dp),
            colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surface),
        ) {
            Column(
                modifier = Modifier.padding(24.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                Icon(
                    imageVector = Icons.Default.CameraAlt,
                    contentDescription = null,
                    tint = VietSageTeal,
                    modifier = Modifier.size(48.dp),
                )
                Text(
                    text = "Cần quyền truy cập Camera",
                    style = MaterialTheme.typography.titleLarge,
                )
                Text(
                    text = "Ứng dụng sử dụng camera để quét mã QR CCCD và dòng MRZ hộ chiếu của khách.",
                    style = MaterialTheme.typography.bodyMedium,
                )
                Button(onClick = onRequestPermission) {
                    Text("Cấp quyền Camera")
                }
            }
        }
    }
}

@Composable
private fun ScanResultCard(
    record: FfiScanRecord,
    isDuplicate: Boolean,
    isPushing: Boolean,
    pushResult: FfiPushResult?,
    onRetryPush: () -> Unit,
    onCopy: () -> Unit,
    onScanNext: () -> Unit,
) {
    val docTypeLabel = when (record.documentType.lowercase()) {
        "cccd" -> "CCCD"
        "passport" -> "Hộ chiếu"
        else -> "Mã vạch"
    }

    Card(
        shape = RoundedCornerShape(20.dp),
        colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surface),
        elevation = CardDefaults.cardElevation(defaultElevation = 8.dp),
        modifier = Modifier.fillMaxWidth(),
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .heightIn(max = 420.dp)
                .verticalScroll(rememberScrollState())
                .padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Row(
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Surface(
                        color = MaterialTheme.colorScheme.primaryContainer,
                        shape = RoundedCornerShape(999.dp),
                    ) {
                        Text(
                            text = docTypeLabel,
                            style = MaterialTheme.typography.labelMedium,
                            color = MaterialTheme.colorScheme.onPrimaryContainer,
                            modifier = Modifier.padding(horizontal = 10.dp, vertical = 4.dp),
                        )
                    }
                    if (isDuplicate) {
                        Surface(
                            color = MaterialTheme.colorScheme.secondaryContainer,
                            shape = RoundedCornerShape(999.dp),
                        ) {
                            Text(
                                text = "Đã quét hôm nay",
                                style = MaterialTheme.typography.labelMedium,
                                color = MaterialTheme.colorScheme.onSecondaryContainer,
                                modifier = Modifier.padding(horizontal = 10.dp, vertical = 4.dp),
                            )
                        }
                    }
                }
                IconButton(onClick = onScanNext, modifier = Modifier.size(28.dp)) {
                    Icon(imageVector = Icons.Default.Close, contentDescription = "Đóng")
                }
            }

            // Push status banner
            when {
                isPushing -> {
                    Surface(
                        color = MaterialTheme.colorScheme.surfaceVariant,
                        shape = RoundedCornerShape(10.dp),
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        Row(
                            modifier = Modifier.padding(10.dp),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(10.dp),
                        ) {
                            CircularProgressIndicator(modifier = Modifier.size(18.dp), strokeWidth = 2.dp)
                            Text("Đang gửi tới máy tính lễ tân...", style = MaterialTheme.typography.bodyMedium)
                        }
                    }
                }

                pushResult != null -> {
                    val delivered = pushResult.delivered
                    Surface(
                        color = if (delivered) VietSageSuccessContainer else MaterialTheme.colorScheme.errorContainer,
                        shape = RoundedCornerShape(10.dp),
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        Row(
                            modifier = Modifier.padding(10.dp),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                        ) {
                            Icon(
                                imageVector = if (delivered) Icons.Default.CheckCircle else Icons.Default.ErrorOutline,
                                contentDescription = null,
                                tint = if (delivered) VietSageSuccess else VietSageError,
                                modifier = Modifier.size(20.dp),
                            )
                            Column(modifier = Modifier.weight(1f)) {
                                Text(
                                    text = if (delivered) {
                                        "Đã gửi tới ${pushResult.targetLabel ?: "máy tính lễ tân"}"
                                    } else {
                                        pushResult.errorMessage
                                            ?: pushResult.reason
                                            ?: "Chưa gửi được tới máy tính lễ tân"
                                    },
                                    style = MaterialTheme.typography.bodyMedium,
                                    color = if (delivered) {
                                        Color(0xFF14532D)
                                    } else {
                                        MaterialTheme.colorScheme.onErrorContainer
                                    },
                                    fontWeight = FontWeight.Medium,
                                )
                                if (pushResult.missingBcaFields.isNotEmpty()) {
                                    Text(
                                        text = "Thiếu trường BCA: ${pushResult.missingBcaFields.joinToString(", ")}",
                                        style = MaterialTheme.typography.labelMedium,
                                        color = MaterialTheme.colorScheme.onErrorContainer,
                                    )
                                }
                            }
                        }
                    }
                }
            }

            Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                ScanFieldRow("Họ và tên", record.fullName)
                ScanFieldRow("Số giấy tờ", record.documentNumber)
                ScanFieldRow("Ngày sinh", record.dateOfBirth)
                ScanFieldRow("Giới tính", record.gender)
                ScanFieldRow("Quốc tịch", record.nationality)
                ScanFieldRow("Địa chỉ", record.address)
            }

            HorizontalDivider()

            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                OutlinedButton(
                    onClick = onRetryPush,
                    enabled = !isPushing,
                    modifier = Modifier.weight(1f),
                    contentPadding = PaddingValues(horizontal = 8.dp, vertical = 10.dp),
                ) {
                    Icon(imageVector = Icons.Default.Send, contentDescription = null, modifier = Modifier.size(16.dp))
                    Spacer(modifier = Modifier.width(4.dp))
                    Text("Gửi lại", maxLines = 1)
                }
                OutlinedButton(
                    onClick = onCopy,
                    modifier = Modifier.weight(1f),
                    contentPadding = PaddingValues(horizontal = 8.dp, vertical = 10.dp),
                ) {
                    Icon(imageVector = Icons.Default.ContentCopy, contentDescription = null, modifier = Modifier.size(16.dp))
                    Spacer(modifier = Modifier.width(4.dp))
                    Text("Sao chép", maxLines = 1)
                }
                Button(
                    onClick = onScanNext,
                    modifier = Modifier.weight(1f),
                    contentPadding = PaddingValues(horizontal = 8.dp, vertical = 10.dp),
                ) {
                    Text("Quét tiếp", maxLines = 1)
                }
            }
        }
    }
}

@Composable
private fun ScanFieldRow(label: String, value: String) {
    if (value.isBlank()) return
    Row(
        modifier = Modifier.fillMaxWidth(),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Text(
            text = "$label:",
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.width(88.dp),
        )
        Text(
            text = value,
            style = MaterialTheme.typography.bodyLarge,
            fontWeight = FontWeight.Medium,
            color = MaterialTheme.colorScheme.onSurface,
            modifier = Modifier.weight(1f),
        )
    }
}

@Composable
private fun RecentScansDialog(
    records: List<FfiScanRecord>,
    onSelect: (FfiScanRecord) -> Unit,
    onDelete: (Long) -> Unit,
    onExportExcel: () -> Unit,
    onDismiss: () -> Unit,
) {
    Dialog(
        onDismissRequest = onDismiss,
        properties = DialogProperties(usePlatformDefaultWidth = false),
    ) {
        Surface(
            shape = RoundedCornerShape(20.dp),
            color = MaterialTheme.colorScheme.surface,
            modifier = Modifier
                .fillMaxWidth()
                .padding(16.dp)
                .heightIn(max = 560.dp),
        ) {
            Column(modifier = Modifier.fillMaxWidth()) {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(horizontal = 16.dp, vertical = 14.dp),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(
                        text = "Lịch sử quét (${records.size})",
                        style = MaterialTheme.typography.titleLarge,
                    )
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        TextButton(onClick = onExportExcel) {
                            Text("Xuất Excel")
                        }
                        IconButton(onClick = onDismiss) {
                            Icon(imageVector = Icons.Default.Close, contentDescription = "Đóng")
                        }
                    }
                }
                HorizontalDivider()

                if (records.isEmpty()) {
                    Box(
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(32.dp),
                        contentAlignment = Alignment.Center,
                    ) {
                        Text(
                            text = "Chưa có bản ghi quét nào.",
                            style = MaterialTheme.typography.bodyMedium,
                        )
                    }
                } else {
                    LazyColumn(
                        contentPadding = PaddingValues(12.dp),
                        verticalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        items(records, key = { it.id ?: it.documentNumber.hashCode().toLong() }) { item ->
                            Card(
                                shape = RoundedCornerShape(12.dp),
                                colors = CardDefaults.cardColors(
                                    containerColor = MaterialTheme.colorScheme.surfaceVariant,
                                ),
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .clickable { onSelect(item) },
                            ) {
                                Row(
                                    modifier = Modifier
                                        .fillMaxWidth()
                                        .padding(12.dp),
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.SpaceBetween,
                                ) {
                                    Column(modifier = Modifier.weight(1f)) {
                                        Text(
                                            text = item.fullName.ifBlank { item.documentNumber },
                                            style = MaterialTheme.typography.titleMedium,
                                            maxLines = 1,
                                            overflow = TextOverflow.Ellipsis,
                                        )
                                        Text(
                                            text = "${item.documentType.uppercase()} • ${item.documentNumber}",
                                            style = MaterialTheme.typography.bodyMedium,
                                            maxLines = 1,
                                            overflow = TextOverflow.Ellipsis,
                                        )
                                    }
                                    item.id?.let { id ->
                                        IconButton(onClick = { onDelete(id) }) {
                                            Icon(
                                                imageVector = Icons.Default.Delete,
                                                contentDescription = "Xóa",
                                                tint = MaterialTheme.colorScheme.error,
                                            )
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
