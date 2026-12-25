package com.example.vietsage_khachsan

import android.content.Intent
import android.os.Bundle
import android.os.SystemClock
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.viewModels
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.unit.dp
import com.example.vietsage_khachsan.ui.components.AutoUpdateDialog
import com.example.vietsage_khachsan.ui.screens.BuongPhongHomeScreen
import com.example.vietsage_khachsan.ui.screens.ScanHomeScreen
import com.example.vietsage_khachsan.ui.screens.UnifiedLoginScreen
import com.example.vietsage_khachsan.ui.theme.VietSageTheme
import com.example.vietsage_khachsan.viewmodel.AppViewModel

class MainActivity : ComponentActivity() {

    private val appViewModel: AppViewModel by viewModels()
    private var lastUpdateCheckElapsedMs: Long = 0L

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        handleDeepLinkIntent(intent)

        setContent {
            VietSageTheme {
                VietSageAppRoot(viewModel = appViewModel)
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        handleDeepLinkIntent(intent)
    }

    override fun onResume() {
        super.onResume()
        val now = SystemClock.elapsedRealtime()
        if (lastUpdateCheckElapsedMs == 0L || now - lastUpdateCheckElapsedMs >= UPDATE_COOLDOWN_MS) {
            lastUpdateCheckElapsedMs = now
            appViewModel.checkForUpdate(silentIfLatest = true)
        }
    }

    private fun handleDeepLinkIntent(intent: Intent?) {
        val dataUrl = intent?.dataString?.trim()
        if (!dataUrl.isNullOrEmpty() &&
            (dataUrl.contains("/g/") || dataUrl.contains("/hotels/"))
        ) {
            appViewModel.handleDeepLink(dataUrl)
        }
    }

    companion object {
        private const val UPDATE_COOLDOWN_MS = 5 * 60 * 1000L
    }
}

@Composable
private fun VietSageAppRoot(viewModel: AppViewModel) {
    val uiState by viewModel.uiState.collectAsState()
    val context = LocalContext.current
    val snackbarHostState = remember { SnackbarHostState() }

    LaunchedEffect(uiState.toastMessage) {
        val message = uiState.toastMessage
        if (!message.isNullOrBlank()) {
            snackbarHostState.showSnackbar(message)
            viewModel.clearToast()
        }
    }

    Scaffold(
        snackbarHost = { SnackbarHost(hostState = snackbarHostState) },
    ) { _ ->
        when {
            uiState.isBootstrapping -> {
                BootstrapSplashScreen()
            }

            uiState.activeModule == AppViewModel.MODULE_SCAN -> {
                ScanHomeScreen(
                    uiState = uiState,
                    onFrameDetected = viewModel::onCameraFrameDetected,
                    onResumeScanning = viewModel::resumeScanning,
                    onRetryPush = viewModel::retryPush,
                    onSelectScanRecord = viewModel::selectScanRecord,
                    onDeleteScanRecord = viewModel::deleteScanRecord,
                    onSelectHotel = viewModel::selectHotel,
                    onRefreshIntakeStatus = viewModel::refreshIntakeStatus,
                    onExportExcel = { viewModel.exportExcel(context) },
                    onCheckUpdate = { viewModel.checkForUpdate(silentIfLatest = false) },
                    onLogout = viewModel::logout,
                    onShowMessage = viewModel::showToast,
                )
            }

            uiState.activeModule == AppViewModel.MODULE_BUONG_PHONG -> {
                BuongPhongHomeScreen(
                    uiState = uiState,
                    onSelectFilter = viewModel::loadRooms,
                    onRefresh = { viewModel.loadRooms() },
                    onQrRoomScanned = viewModel::onQrRoomScanned,
                    onOpenRoomDetail = { room -> viewModel.openRoomDetail(room.rawJson) },
                    onCloseRoomDetail = viewModel::closeRoomDetail,
                    onMarkRoomReady = viewModel::markRoomReady,
                    onRecleanRoom = viewModel::recleanRoom,
                    onTaskAction = viewModel::performTaskAction,
                    onReconnectRealtime = viewModel::connectRealtime,
                    onCheckUpdate = { viewModel.checkForUpdate(silentIfLatest = false) },
                    onLogout = viewModel::logout,
                )
            }

            else -> {
                UnifiedLoginScreen(
                    initialEmail = uiState.lastEmail,
                    isLoading = uiState.isLoading,
                    isCheckingUpdate = uiState.isCheckingUpdate,
                    errorMessage = uiState.errorMessage,
                    onLogin = viewModel::login,
                    onCheckUpdate = { viewModel.checkForUpdate(silentIfLatest = false) },
                    onClearError = viewModel::clearError,
                )
            }
        }
    }

    val updateCheck = uiState.updateCheck
    if (uiState.showUpdateDialog && updateCheck != null) {
        AutoUpdateDialog(
            updateCheck = updateCheck,
            isDownloading = uiState.isDownloadingUpdate,
            errorMessage = uiState.updateError,
            onInstallClick = { viewModel.downloadAndInstallUpdate(context) },
            onDismiss = viewModel::dismissUpdateDialog,
        )
    }
}

@Composable
private fun BootstrapSplashScreen() {
    Box(
        modifier = Modifier
            .fillMaxSize()
            .background(MaterialTheme.colorScheme.background)
            .padding(24.dp),
        contentAlignment = Alignment.Center,
    ) {
        Column(
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(16.dp),
        ) {
            Image(
                painter = painterResource(id = R.drawable.vietsage_logo),
                contentDescription = "VietSage Logo",
                modifier = Modifier
                    .size(84.dp)
                    .clip(RoundedCornerShape(20.dp)),
            )
            Text(
                text = "VietSage",
                style = MaterialTheme.typography.headlineSmall,
            )
            CircularProgressIndicator(modifier = Modifier.size(28.dp), strokeWidth = 3.dp)
        }
    }
}
