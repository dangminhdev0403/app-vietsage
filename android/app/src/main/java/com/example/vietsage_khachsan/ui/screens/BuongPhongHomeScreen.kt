package com.example.vietsage_khachsan.ui.screens

import android.Manifest
import android.annotation.SuppressLint
import android.content.pm.PackageManager
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.Preview
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.view.PreviewView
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
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.Logout
import androidx.compose.material.icons.filled.AccountCircle
import androidx.compose.material.icons.filled.CheckCircle
import androidx.compose.material.icons.filled.CleaningServices
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.Language
import androidx.compose.material.icons.filled.QrCodeScanner
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material.icons.filled.Replay
import androidx.compose.material.icons.filled.SystemUpdate
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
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
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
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
import com.example.vietsage_khachsan.platform.RealtimeConnectionState
import com.example.vietsage_khachsan.ui.theme.VietSageAmber
import com.example.vietsage_khachsan.ui.theme.VietSageAmberContainer
import com.example.vietsage_khachsan.ui.theme.VietSageError
import com.example.vietsage_khachsan.ui.theme.VietSageErrorContainer
import com.example.vietsage_khachsan.ui.theme.VietSageOnAmberContainer
import com.example.vietsage_khachsan.ui.theme.VietSageOnErrorContainer
import com.example.vietsage_khachsan.ui.theme.VietSageSuccess
import com.example.vietsage_khachsan.ui.theme.VietSageSuccessContainer
import com.example.vietsage_khachsan.viewmodel.AppUiState
import com.example.vietsage_khachsan.viewmodel.RoomItem
import com.example.vietsage_khachsan.viewmodel.TaskItem
import uniffi.vietsage_core.ffiCanCompleteRoom
import java.util.concurrent.Executors

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun BuongPhongHomeScreen(
    uiState: AppUiState,
    onSelectFilter: (String?) -> Unit,
    onRefresh: () -> Unit,
    onQrRoomScanned: (String) -> Unit,
    onOpenRoomDetail: (RoomItem) -> Unit,
    onCloseRoomDetail: () -> Unit,
    onMarkRoomReady: (String) -> Unit,
    onRecleanRoom: (String, String?) -> Unit,
    onTaskAction: (taskId: String, action: String) -> Unit,
    onReconnectRealtime: () -> Unit,
    onCheckUpdate: () -> Unit,
    onLogout: () -> Unit,
) {
    var showQrScanner by remember { mutableStateOf(false) }
    var showProfileDialog by remember { mutableStateOf(false) }
    var activeWebUrl by remember { mutableStateOf<String?>(null) }

    val filters = remember {
        listOf(
            null to "Tất cả",
            "DIRTY" to "Cần dọn",
            "CLEANING" to "Đang dọn",
            "CLEAN" to "Đã dọn",
        )
    }

    val hotelName = uiState.account?.hotelName?.takeIf { it.isNotBlank() } ?: "Buồng phòng"

    Scaffold(
        topBar = {
            TopAppBar(
                colors = TopAppBarDefaults.topAppBarColors(
                    containerColor = MaterialTheme.colorScheme.surface,
                ),
                title = {
                    Column {
                        Text(
                            text = hotelName,
                            style = MaterialTheme.typography.titleLarge,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                        RealtimeStatusBadge(
                            state = uiState.realtimeState,
                            onClick = onReconnectRealtime,
                        )
                    }
                },
                actions = {
                    IconButton(onClick = onRefresh) {
                        Icon(imageVector = Icons.Default.Refresh, contentDescription = "Làm mới")
                    }
                    IconButton(onClick = { showQrScanner = true }) {
                        Icon(imageVector = Icons.Default.QrCodeScanner, contentDescription = "Quét QR phòng")
                    }
                    IconButton(onClick = { showProfileDialog = true }) {
                        Icon(imageVector = Icons.Default.AccountCircle, contentDescription = "Tài khoản")
                    }
                },
            )
        },
        containerColor = MaterialTheme.colorScheme.background,
    ) { innerPadding ->
        Column(
            modifier = Modifier
                .fillMaxSize()
                .padding(innerPadding),
        ) {
            LazyRow(
                contentPadding = PaddingValues(horizontal = 16.dp, vertical = 10.dp),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                items(filters) { (filterKey, label) ->
                    FilterChip(
                        selected = uiState.selectedRoomStatusFilter == filterKey,
                        onClick = { onSelectFilter(filterKey) },
                        label = { Text(label) },
                    )
                }
            }

            if (uiState.isLoadingRooms && uiState.rooms.isEmpty()) {
                Box(
                    modifier = Modifier.fillMaxSize(),
                    contentAlignment = Alignment.Center,
                ) {
                    CircularProgressIndicator()
                }
            } else if (uiState.rooms.isEmpty()) {
                Box(
                    modifier = Modifier
                        .fillMaxSize()
                        .padding(24.dp),
                    contentAlignment = Alignment.Center,
                ) {
                    Column(
                        horizontalAlignment = Alignment.CenterHorizontally,
                        verticalArrangement = Arrangement.spacedBy(10.dp),
                    ) {
                        Icon(
                            imageVector = Icons.Default.CleaningServices,
                            contentDescription = null,
                            tint = MaterialTheme.colorScheme.onSurfaceVariant,
                            modifier = Modifier.size(44.dp),
                        )
                        Text(
                            text = "Không có phòng nào phù hợp bộ lọc.",
                            style = MaterialTheme.typography.bodyLarge,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                        OutlinedButton(onClick = onRefresh) {
                            Text("Tải lại danh sách")
                        }
                    }
                }
            } else {
                LazyColumn(
                    modifier = Modifier.fillMaxSize(),
                    contentPadding = PaddingValues(horizontal = 16.dp, vertical = 8.dp),
                    verticalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    items(uiState.rooms, key = { it.id }) { room ->
                        RoomCard(
                            room = room,
                            onClick = { onOpenRoomDetail(room) },
                        )
                    }
                }
            }
        }
    }

    if (showQrScanner) {
        RoomQrScannerDialog(
            onCodeDetected = { code ->
                showQrScanner = false
                onQrRoomScanned(code)
            },
            onDismiss = { showQrScanner = false },
        )
    }

    uiState.selectedRoom?.let { room ->
        RoomDetailDialog(
            room = room,
            tasks = uiState.selectedRoomTasks,
            isLoadingTasks = uiState.isLoadingRoomTasks,
            isMutating = uiState.isMutatingRoom,
            onMarkReady = { onMarkRoomReady(room.id) },
            onReclean = { reason -> onRecleanRoom(room.id, reason) },
            onTaskAction = onTaskAction,
            onOpenWebUrl = { url -> activeWebUrl = url },
            onDismiss = onCloseRoomDetail,
        )
    }

    activeWebUrl?.let { url ->
        RoomWebViewDialog(
            url = url,
            onDismiss = { activeWebUrl = null },
        )
    }

    if (showProfileDialog) {
        AlertDialog(
            onDismissRequest = { showProfileDialog = false },
            title = { Text("Tài khoản buồng phòng") },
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
                        text = "Khách sạn: $hotelName",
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
                            showProfileDialog = false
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
                        showProfileDialog = false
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
                TextButton(onClick = { showProfileDialog = false }) {
                    Text("Thoát")
                }
            },
        )
    }
}

@Composable
private fun RealtimeStatusBadge(
    state: RealtimeConnectionState,
    onClick: () -> Unit,
) {
    val (dotColor, label) = when (state) {
        RealtimeConnectionState.CONNECTED -> VietSageSuccess to "Trực tuyến"
        RealtimeConnectionState.CONNECTING -> VietSageAmber to "Đang kết nối..."
        RealtimeConnectionState.ERROR -> VietSageError to "Mất kết nối • Nhấn thử lại"
        RealtimeConnectionState.DISCONNECTED -> Color(0xFF94A3B8) to "Ngoại tuyến"
    }
    Row(
        modifier = Modifier
            .clip(RoundedCornerShape(8.dp))
            .clickable(onClick = onClick)
            .padding(vertical = 2.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Box(
            modifier = Modifier
                .size(8.dp)
                .clip(CircleShape)
                .background(dotColor),
        )
        Text(
            text = label,
            style = MaterialTheme.typography.labelMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}

@Composable
private fun RoomCard(
    room: RoomItem,
    onClick: () -> Unit,
) {
    val (pillBg, pillText) = roomStatusColors(room.status)

    Card(
        shape = RoundedCornerShape(16.dp),
        colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surface),
        elevation = CardDefaults.cardElevation(defaultElevation = 1.dp),
        modifier = Modifier
            .fillMaxWidth()
            .clickable(onClick = onClick),
    ) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(14.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween,
        ) {
            Column(
                modifier = Modifier.weight(1f),
                verticalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                Text(
                    text = room.name,
                    style = MaterialTheme.typography.titleMedium,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                val subtitle = listOfNotNull(
                    room.floor.takeIf { it.isNotBlank() }?.let { "Tầng $it" },
                    room.roomType.takeIf { it.isNotBlank() },
                ).joinToString(" • ")
                if (subtitle.isNotBlank()) {
                    Text(
                        text = subtitle,
                        style = MaterialTheme.typography.bodyMedium,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
                if (!room.note.isNullOrBlank()) {
                    Text(
                        text = room.note,
                        style = MaterialTheme.typography.labelMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
            }

            Spacer(modifier = Modifier.width(10.dp))

            Surface(
                color = pillBg,
                shape = RoundedCornerShape(999.dp),
            ) {
                Text(
                    text = room.statusLabel,
                    style = MaterialTheme.typography.labelMedium,
                    color = pillText,
                    fontWeight = FontWeight.SemiBold,
                    modifier = Modifier.padding(horizontal = 10.dp, vertical = 5.dp),
                )
            }
        }
    }
}

@Composable
private fun RoomDetailDialog(
    room: RoomItem,
    tasks: List<TaskItem>,
    isLoadingTasks: Boolean,
    isMutating: Boolean,
    onMarkReady: () -> Unit,
    onReclean: (String?) -> Unit,
    onTaskAction: (taskId: String, action: String) -> Unit,
    onOpenWebUrl: (String) -> Unit,
    onDismiss: () -> Unit,
) {
    var showRecleanPrompt by remember { mutableStateOf(false) }
    var recleanReason by remember { mutableStateOf("") }
    val canComplete = remember(room.status) { runCatching { ffiCanCompleteRoom(room.status) }.getOrDefault(false) }
    val (pillBg, pillText) = roomStatusColors(room.status)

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
                .heightIn(max = 620.dp),
        ) {
            Column(modifier = Modifier.fillMaxWidth()) {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(horizontal = 16.dp, vertical = 14.dp),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Column(modifier = Modifier.weight(1f)) {
                        Text(
                            text = room.name,
                            style = MaterialTheme.typography.titleLarge,
                        )
                        Spacer(modifier = Modifier.height(4.dp))
                        Surface(
                            color = pillBg,
                            shape = RoundedCornerShape(999.dp),
                        ) {
                            Text(
                                text = room.statusLabel,
                                style = MaterialTheme.typography.labelMedium,
                                color = pillText,
                                fontWeight = FontWeight.SemiBold,
                                modifier = Modifier.padding(horizontal = 10.dp, vertical = 4.dp),
                            )
                        }
                    }
                    IconButton(onClick = onDismiss) {
                        Icon(imageVector = Icons.Default.Close, contentDescription = "Đóng")
                    }
                }
                HorizontalDivider()

                Column(
                    modifier = Modifier
                        .weight(1f, fill = false)
                        .verticalScroll(rememberScrollState())
                        .padding(16.dp),
                    verticalArrangement = Arrangement.spacedBy(12.dp),
                ) {
                    val infoLine = listOfNotNull(
                        room.floor.takeIf { it.isNotBlank() }?.let { "Tầng $it" },
                        room.roomType.takeIf { it.isNotBlank() },
                        room.guestName?.let { "Khách: $it" },
                    ).joinToString(" • ")
                    if (infoLine.isNotBlank()) {
                        Text(
                            text = infoLine,
                            style = MaterialTheme.typography.bodyMedium,
                        )
                    }

                    if (!room.webUrl.isNullOrBlank()) {
                        OutlinedButton(
                            onClick = { onOpenWebUrl(room.webUrl) },
                            modifier = Modifier.fillMaxWidth(),
                        ) {
                            Icon(
                                imageVector = Icons.Default.Language,
                                contentDescription = null,
                                modifier = Modifier.size(18.dp),
                            )
                            Spacer(modifier = Modifier.width(8.dp))
                            Text("Mở trang thông tin phòng")
                        }
                    }

                    Text(
                        text = "Công việc buồng phòng",
                        style = MaterialTheme.typography.titleMedium,
                    )

                    if (isLoadingTasks) {
                        Box(
                            modifier = Modifier
                                .fillMaxWidth()
                                .padding(vertical = 16.dp),
                            contentAlignment = Alignment.Center,
                        ) {
                            CircularProgressIndicator(modifier = Modifier.size(28.dp))
                        }
                    } else if (tasks.isEmpty()) {
                        Surface(
                            color = MaterialTheme.colorScheme.surfaceVariant,
                            shape = RoundedCornerShape(12.dp),
                            modifier = Modifier.fillMaxWidth(),
                        ) {
                            Text(
                                text = "Không có công việc nào đang mở cho phòng này.",
                                style = MaterialTheme.typography.bodyMedium,
                                modifier = Modifier.padding(12.dp),
                            )
                        }
                    } else {
                        tasks.forEach { task ->
                            TaskRowCard(
                                task = task,
                                enabled = !isMutating,
                                onAction = { action -> onTaskAction(task.id, action) },
                            )
                        }
                    }
                }

                HorizontalDivider()

                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(14.dp),
                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    OutlinedButton(
                        onClick = { showRecleanPrompt = true },
                        enabled = !isMutating,
                        modifier = Modifier.weight(1f),
                    ) {
                        Icon(
                            imageVector = Icons.Default.Replay,
                            contentDescription = null,
                            modifier = Modifier.size(18.dp),
                        )
                        Spacer(modifier = Modifier.width(6.dp))
                        Text("Dọn lại", maxLines = 1)
                    }
                    if (canComplete) {
                        Button(
                            onClick = onMarkReady,
                            enabled = !isMutating,
                            modifier = Modifier.weight(1f),
                        ) {
                            Icon(
                                imageVector = Icons.Default.CheckCircle,
                                contentDescription = null,
                                modifier = Modifier.size(18.dp),
                            )
                            Spacer(modifier = Modifier.width(6.dp))
                            Text("Hoàn thành", maxLines = 1)
                        }
                    }
                }
            }
        }
    }

    if (showRecleanPrompt) {
        AlertDialog(
            onDismissRequest = { showRecleanPrompt = false },
            title = { Text("Yêu cầu dọn lại phòng") },
            text = {
                OutlinedTextField(
                    value = recleanReason,
                    onValueChange = { recleanReason = it },
                    label = { Text("Lý do (không bắt buộc)") },
                    placeholder = { Text("VD: Kiểm tra lại khăn tắm, vệ sinh sàn...") },
                    modifier = Modifier.fillMaxWidth(),
                )
            },
            confirmButton = {
                Button(
                    onClick = {
                        showRecleanPrompt = false
                        onReclean(recleanReason)
                        recleanReason = ""
                    },
                ) {
                    Text("Gửi yêu cầu")
                }
            },
            dismissButton = {
                TextButton(onClick = { showRecleanPrompt = false }) {
                    Text("Hủy")
                }
            },
        )
    }
}

@Composable
private fun TaskRowCard(
    task: TaskItem,
    enabled: Boolean,
    onAction: (String) -> Unit,
) {
    val upperStatus = task.status.uppercase()
    Card(
        shape = RoundedCornerShape(12.dp),
        colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceVariant),
        modifier = Modifier.fillMaxWidth(),
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(12.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    text = task.title,
                    style = MaterialTheme.typography.titleMedium,
                    modifier = Modifier.weight(1f),
                )
                Text(
                    text = taskStatusLabel(upperStatus),
                    style = MaterialTheme.typography.labelMedium,
                    color = MaterialTheme.colorScheme.primary,
                    fontWeight = FontWeight.SemiBold,
                )
            }
            if (task.description.isNotBlank()) {
                Text(
                    text = task.description,
                    style = MaterialTheme.typography.bodyMedium,
                )
            }
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                when (upperStatus) {
                    "PENDING", "OPEN", "UNASSIGNED" -> {
                        OutlinedButton(
                            onClick = { onAction("claim") },
                            enabled = enabled,
                        ) {
                            Text("Nhận việc")
                        }
                        Button(
                            onClick = { onAction("start") },
                            enabled = enabled,
                        ) {
                            Text("Bắt đầu")
                        }
                    }

                    "ASSIGNED", "CLAIMED" -> {
                        Button(
                            onClick = { onAction("start") },
                            enabled = enabled,
                        ) {
                            Text("Bắt đầu")
                        }
                    }

                    "IN_PROGRESS", "STARTED" -> {
                        Button(
                            onClick = { onAction("complete") },
                            enabled = enabled,
                        ) {
                            Text("Hoàn thành")
                        }
                    }

                    "COMPLETED", "DONE" -> {
                        OutlinedButton(
                            onClick = { onAction("reopen") },
                            enabled = enabled,
                        ) {
                            Text("Mở lại")
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun RoomQrScannerDialog(
    onCodeDetected: (String) -> Unit,
    onDismiss: () -> Unit,
) {
    val context = LocalContext.current
    val lifecycleOwner = LocalLifecycleOwner.current
    var manualCode by remember { mutableStateOf("") }
    var detectedOnce by remember { mutableStateOf(false) }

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

    Dialog(
        onDismissRequest = onDismiss,
        properties = DialogProperties(usePlatformDefaultWidth = false),
    ) {
        Surface(
            shape = RoundedCornerShape(20.dp),
            color = MaterialTheme.colorScheme.surface,
            modifier = Modifier
                .fillMaxWidth()
                .padding(16.dp),
        ) {
            Column(
                modifier = Modifier.fillMaxWidth(),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(horizontal = 16.dp, vertical = 12.dp),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(
                        text = "Quét mã QR phòng",
                        style = MaterialTheme.typography.titleLarge,
                    )
                    IconButton(onClick = onDismiss) {
                        Icon(imageVector = Icons.Default.Close, contentDescription = "Đóng")
                    }
                }

                Box(
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(260.dp)
                        .padding(horizontal = 16.dp)
                        .clip(RoundedCornerShape(16.dp))
                        .background(Color.Black),
                    contentAlignment = Alignment.Center,
                ) {
                    if (hasCameraPermission) {
                        val previewView = remember {
                            PreviewView(context).apply {
                                scaleType = PreviewView.ScaleType.FILL_CENTER
                            }
                        }
                        DisposableEffect(lifecycleOwner) {
                            val executor = Executors.newSingleThreadExecutor()
                            val analyzer = CameraScannerAnalyzer(
                                throttleMs = 250L,
                                enableBarcode = true,
                                enableOcr = false,
                                onResult = { frame ->
                                    val code = frame.barcodes.firstOrNull()
                                    if (!detectedOnce && !code.isNullOrBlank()) {
                                        detectedOnce = true
                                        onCodeDetected(code)
                                    }
                                },
                            )
                            val future = ProcessCameraProvider.getInstance(context)
                            future.addListener(
                                {
                                    val provider = runCatching { future.get() }.getOrNull() ?: return@addListener
                                    val preview = Preview.Builder().build().also {
                                        it.surfaceProvider = previewView.surfaceProvider
                                    }
                                    val analysis = ImageAnalysis.Builder()
                                        .setBackpressureStrategy(ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST)
                                        .build()
                                        .also { it.setAnalyzer(executor, analyzer) }
                                    runCatching {
                                        provider.unbindAll()
                                        provider.bindToLifecycle(
                                            lifecycleOwner,
                                            CameraSelector.DEFAULT_BACK_CAMERA,
                                            preview,
                                            analysis,
                                        )
                                    }
                                },
                                ContextCompat.getMainExecutor(context),
                            )
                            onDispose {
                                runCatching { future.get().unbindAll() }
                                analyzer.close()
                                executor.shutdown()
                            }
                        }
                        AndroidView(factory = { previewView }, modifier = Modifier.fillMaxSize())
                    } else {
                        Button(onClick = { permissionLauncher.launch(Manifest.permission.CAMERA) }) {
                            Text("Cấp quyền Camera")
                        }
                    }
                }

                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(horizontal = 16.dp, vertical = 12.dp),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    OutlinedTextField(
                        value = manualCode,
                        onValueChange = { manualCode = it },
                        label = { Text("Hoặc nhập số phòng / mã QR") },
                        singleLine = true,
                        modifier = Modifier.weight(1f),
                    )
                    Button(
                        onClick = {
                            if (manualCode.isNotBlank()) {
                                onCodeDetected(manualCode.trim())
                            }
                        },
                        enabled = manualCode.isNotBlank(),
                    ) {
                        Text("Tìm")
                    }
                }
            }
        }
    }
}

@SuppressLint("SetJavaScriptEnabled")
@Composable
private fun RoomWebViewDialog(
    url: String,
    onDismiss: () -> Unit,
) {
    Dialog(
        onDismissRequest = onDismiss,
        properties = DialogProperties(usePlatformDefaultWidth = false),
    ) {
        Surface(
            modifier = Modifier
                .fillMaxSize()
                .padding(12.dp),
            shape = RoundedCornerShape(18.dp),
            color = MaterialTheme.colorScheme.surface,
        ) {
            Column(modifier = Modifier.fillMaxSize()) {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(horizontal = 16.dp, vertical = 10.dp),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(
                        text = "Trang thông tin phòng",
                        style = MaterialTheme.typography.titleMedium,
                    )
                    IconButton(onClick = onDismiss) {
                        Icon(imageVector = Icons.Default.Close, contentDescription = "Đóng")
                    }
                }
                HorizontalDivider()
                AndroidView(
                    factory = { ctx ->
                        WebView(ctx).apply {
                            settings.javaScriptEnabled = true
                            settings.domStorageEnabled = true
                            webViewClient = WebViewClient()
                            loadUrl(url)
                        }
                    },
                    modifier = Modifier.fillMaxSize(),
                )
            }
        }
    }
}

private fun roomStatusColors(status: String): Pair<Color, Color> {
    return when (status.uppercase()) {
        "CLEAN", "READY", "INSPECTED", "AVAILABLE" -> VietSageSuccessContainer to Color(0xFF14532D)
        "CLEANING", "IN_PROGRESS" -> VietSageAmberContainer to VietSageOnAmberContainer
        "DIRTY", "NEEDS_CLEANING", "RECLEAN", "OUT_OF_ORDER" -> VietSageErrorContainer to VietSageOnErrorContainer
        else -> Color(0xFFE2E8F0) to Color(0xFF334155)
    }
}

private fun taskStatusLabel(status: String): String {
    return when (status.uppercase()) {
        "PENDING", "OPEN", "UNASSIGNED" -> "Chờ xử lý"
        "ASSIGNED", "CLAIMED" -> "Đã nhận"
        "IN_PROGRESS", "STARTED" -> "Đang thực hiện"
        "BLOCKED" -> "Tạm dừng"
        "COMPLETED", "DONE" -> "Hoàn thành"
        else -> status
    }
}
