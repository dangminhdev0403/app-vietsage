package com.example.vietsage_khachsan.viewmodel

import android.app.Application
import android.content.Context
import android.content.Intent
import android.os.SystemClock
import androidx.core.content.FileProvider
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import com.example.vietsage_khachsan.BuildConfig
import com.example.vietsage_khachsan.platform.ApkInstaller
import com.example.vietsage_khachsan.platform.RealtimeConnectionState
import com.example.vietsage_khachsan.platform.RealtimeSocketManager
import com.example.vietsage_khachsan.platform.ScanBeepPlayer
import com.example.vietsage_khachsan.platform.SessionStorage
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import uniffi.vietsage_core.FfiAccountSummary
import uniffi.vietsage_core.FfiBarcodeInput
import uniffi.vietsage_core.FfiException
import uniffi.vietsage_core.FfiPushResult
import uniffi.vietsage_core.FfiScanRecord
import uniffi.vietsage_core.FfiUpdateCheck
import uniffi.vietsage_core.VietSageEngine
import uniffi.vietsage_core.ffiAnalyzeDetections
import uniffi.vietsage_core.ffiExtractQrToken
import uniffi.vietsage_core.ffiMatchRoomQr
import uniffi.vietsage_core.ffiRoomStatusLabel
import java.io.File
import java.util.concurrent.atomic.AtomicBoolean

data class ScanHotelOption(
    val id: String,
    val name: String,
    val code: String = "",
    val isOnline: Boolean = false,
)

data class IntakeStatusSummary(
    val isOnline: Boolean = false,
    val activeReceivers: Int = 0,
    val targetLabel: String? = null,
    val message: String? = null,
)

data class RoomItem(
    val id: String,
    val code: String,
    val name: String,
    val floor: String,
    val roomType: String,
    val status: String,
    val statusLabel: String,
    val qrCode: String,
    val webUrl: String?,
    val guestName: String?,
    val note: String?,
    val rawJson: String,
)

data class TaskItem(
    val id: String,
    val title: String,
    val status: String,
    val priority: String,
    val roomId: String,
    val description: String,
    val assignedTo: String?,
    val rawJson: String,
)

data class AppUiState(
    val isBootstrapping: Boolean = true,
    val activeModule: String? = null, // null | "scan" | "buongPhong"
    val account: FfiAccountSummary? = null,
    val lastEmail: String = "",
    val scanHotels: List<ScanHotelOption> = emptyList(),
    val selectedHotelId: String = "",
    val intakeStatusJson: String? = null,
    val intakeStatus: IntakeStatusSummary = IntakeStatusSummary(),
    val lastScanRecord: FfiScanRecord? = null,
    val lastScanIsDuplicate: Boolean = false,
    val lastPushResult: FfiPushResult? = null,
    val isPushingScan: Boolean = false,
    val isScanPaused: Boolean = false,
    val recentScans: List<FfiScanRecord> = emptyList(),
    val rooms: List<RoomItem> = emptyList(),
    val roomsRawJson: String = "[]",
    val selectedRoomStatusFilter: String? = null,
    val selectedRoom: RoomItem? = null,
    val selectedRoomTasks: List<TaskItem> = emptyList(),
    val isLoadingRooms: Boolean = false,
    val isLoadingRoomTasks: Boolean = false,
    val isMutatingRoom: Boolean = false,
    val realtimeState: RealtimeConnectionState = RealtimeConnectionState.DISCONNECTED,
    val isLoading: Boolean = false,
    val errorMessage: String? = null,
    val toastMessage: String? = null,
    val updateCheck: FfiUpdateCheck? = null,
    val showUpdateDialog: Boolean = false,
    val isCheckingUpdate: Boolean = false,
    val isDownloadingUpdate: Boolean = false,
    val downloadedApkPath: String? = null,
    val updateError: String? = null,
    val pendingDeepLinkUrl: String? = null,
)

class AppViewModel(application: Application) : AndroidViewModel(application) {

    private val appContext: Context = application.applicationContext
    private val sessionStorage = SessionStorage(appContext)
    private val realtimeSocketManager = RealtimeSocketManager()
    private val beepPlayer = ScanBeepPlayer(appContext)
    private val engine: VietSageEngine = VietSageEngine(
        dbPath = File(appContext.filesDir, "vietsage_scan.db").absolutePath,
        baseUrl = null,
    )

    private val _uiState = MutableStateFlow(
        AppUiState(lastEmail = sessionStorage.lastEmail.orEmpty())
    )
    val uiState: StateFlow<AppUiState> = _uiState.asStateFlow()

    private val isAnalyzingFrame = AtomicBoolean(false)
    @Volatile
    private var lastFrameDocKey: String = ""
    @Volatile
    private var lastFrameTimestampMs: Long = 0L
    private var realtimeRefreshJob: Job? = null

    init {
        viewModelScope.launch {
            realtimeSocketManager.connectionState.collect { state ->
                _uiState.update { it.copy(realtimeState = state) }
            }
        }
        bootstrap()
    }

    private fun bootstrap() {
        viewModelScope.launch {
            _uiState.update { it.copy(isBootstrapping = true, errorMessage = null) }
            try {
                val savedModule = normalizeModule(sessionStorage.activeModule)
                when (savedModule) {
                    MODULE_SCAN -> {
                        val savedJson = sessionStorage.scanSessionJson
                        if (!savedJson.isNullOrBlank()) {
                            val restoredJson = withContext(Dispatchers.IO) {
                                engine.restoreScanSession(savedJson)
                            }
                            val syncedJson = withContext(Dispatchers.IO) {
                                runCatching { engine.scanSyncContext() }.getOrElse { err ->
                                    if (isAuthExpiredError(err)) throw err
                                    restoredJson
                                }
                            }
                            sessionStorage.scanSessionJson = syncedJson
                            applyScanSession(syncedJson, fallbackAccount = null)
                            loadRecentScans()
                            refreshIntakeStatus()
                        }
                    }

                    MODULE_BUONG_PHONG -> {
                        val savedJson = sessionStorage.bpSessionJson
                        if (!savedJson.isNullOrBlank()) {
                            withContext(Dispatchers.IO) {
                                engine.restoreBuongphongSession(savedJson)
                            }
                            val profileJson = withContext(Dispatchers.IO) {
                                runCatching { engine.bpGetProfile() }.getOrElse { err ->
                                    if (isAuthExpiredError(err)) throw err
                                    savedJson
                                }
                            }
                            val account = parseBpAccount(
                                profileJson = profileJson,
                                sessionJson = savedJson,
                                fallbackHotelId = sessionStorage.bpHotelId.orEmpty(),
                                fallbackEmail = sessionStorage.lastEmail.orEmpty(),
                            )
                            if (account.hotelId.isNotBlank()) {
                                sessionStorage.bpHotelId = account.hotelId
                            }
                            _uiState.update {
                                it.copy(
                                    activeModule = MODULE_BUONG_PHONG,
                                    account = account,
                                    selectedHotelId = account.hotelId,
                                    isBootstrapping = false,
                                )
                            }
                            loadRooms(null)
                            connectRealtime()
                            consumePendingDeepLinkIfReady()
                            return@launch
                        }
                    }
                }
            } catch (e: Exception) {
                if (isAuthExpiredError(e)) {
                    sessionStorage.clearAllSessions()
                    withContext(Dispatchers.IO) {
                        runCatching { engine.logoutAll() }
                    }
                }
                _uiState.update {
                    it.copy(
                        activeModule = null,
                        account = null,
                        errorMessage = null,
                    )
                }
            } finally {
                _uiState.update { it.copy(isBootstrapping = false) }
            }
        }
    }

    fun login(email: String, password: String, mode: String) {
        val trimmedEmail = email.trim()
        if (trimmedEmail.isEmpty() || password.isEmpty()) {
            _uiState.update { it.copy(errorMessage = "Vui lòng nhập đầy đủ email và mật khẩu.") }
            return
        }

        viewModelScope.launch {
            _uiState.update { it.copy(isLoading = true, errorMessage = null) }
            try {
                val ffiMode = when (mode) {
                    MODULE_BUONG_PHONG, "buong_phong" -> "buong_phong"
                    MODULE_SCAN -> "scan"
                    else -> "auto"
                }
                val result = withContext(Dispatchers.IO) {
                    engine.loginUnified(
                        email = trimmedEmail,
                        password = password,
                        mode = ffiMode,
                        preferredHotelId = sessionStorage.bpHotelId,
                    )
                }

                val module = normalizeModule(result.activeModule) ?: MODULE_SCAN
                sessionStorage.lastEmail = trimmedEmail
                sessionStorage.activeModule = module

                if (module == MODULE_SCAN) {
                    sessionStorage.scanSessionJson = result.sessionJson
                    applyScanSession(result.sessionJson, fallbackAccount = result.account)
                    _uiState.update {
                        it.copy(
                            isLoading = false,
                            lastEmail = trimmedEmail,
                            toastMessage = "Đăng nhập thành công",
                        )
                    }
                    loadRecentScans()
                    refreshIntakeStatus()
                } else {
                    sessionStorage.bpSessionJson = result.sessionJson
                    if (result.account.hotelId.isNotBlank()) {
                        sessionStorage.bpHotelId = result.account.hotelId
                    }
                    _uiState.update {
                        it.copy(
                            activeModule = MODULE_BUONG_PHONG,
                            account = result.account,
                            selectedHotelId = result.account.hotelId,
                            lastEmail = trimmedEmail,
                            isLoading = false,
                            toastMessage = "Đăng nhập thành công",
                        )
                    }
                    loadRooms(null)
                    connectRealtime()
                    consumePendingDeepLinkIfReady()
                }
            } catch (e: Exception) {
                _uiState.update {
                    it.copy(
                        isLoading = false,
                        errorMessage = formatError(e),
                    )
                }
            }
        }
    }

    fun logout() {
        realtimeRefreshJob?.cancel()
        realtimeSocketManager.disconnect()
        sessionStorage.clearAllSessions()
        val preservedEmail = sessionStorage.lastEmail.orEmpty()
        viewModelScope.launch {
            withContext(Dispatchers.IO) {
                runCatching { engine.logoutAll() }
            }
            _uiState.update {
                AppUiState(
                    isBootstrapping = false,
                    lastEmail = preservedEmail,
                    toastMessage = "Đã đăng xuất",
                )
            }
        }
    }

    // -------------------------------------------------------------------------
    // Scan Module
    // -------------------------------------------------------------------------

    fun onCameraFrameDetected(barcodes: List<String>, ocrLines: List<String>) {
        val currentState = _uiState.value
        if (currentState.activeModule != MODULE_SCAN || currentState.isScanPaused) return
        if (barcodes.isEmpty() && ocrLines.isEmpty()) return
        if (!isAnalyzingFrame.compareAndSet(false, true)) return

        viewModelScope.launch {
            try {
                val barcodeInputs = barcodes.map { raw ->
                    FfiBarcodeInput(
                        rawValue = raw,
                        displayValue = raw,
                        rawBytes = null,
                        format = "qr_code",
                    )
                }
                val detected = withContext(Dispatchers.Default) {
                    ffiAnalyzeDetections(barcodeInputs, ocrLines)
                } ?: return@launch

                val docKey = "${detected.documentType}:${detected.documentNumber}:${detected.fullName}"
                val now = SystemClock.elapsedRealtime()
                if (docKey == lastFrameDocKey && now - lastFrameTimestampMs < 2_500L) {
                    return@launch
                }
                lastFrameDocKey = docKey
                lastFrameTimestampMs = now

                beepPlayer.playBeep(vibrate = true)

                val insertResult = withContext(Dispatchers.IO) {
                    engine.scanInsertRecord(detected, true)
                }

                _uiState.update {
                    it.copy(
                        isScanPaused = true,
                        lastScanRecord = insertResult.record,
                        lastScanIsDuplicate = insertResult.isDuplicateToday,
                        lastPushResult = null,
                    )
                }

                loadRecentScans()

                val hotelId = _uiState.value.selectedHotelId
                if (hotelId.isNotBlank()) {
                    pushScanRecordInternal(hotelId, insertResult.record)
                }
            } catch (e: Exception) {
                _uiState.update { it.copy(toastMessage = formatError(e)) }
            } finally {
                isAnalyzingFrame.set(false)
            }
        }
    }

    fun resumeScanning() {
        lastFrameDocKey = ""
        _uiState.update {
            it.copy(
                isScanPaused = false,
                lastScanRecord = null,
                lastScanIsDuplicate = false,
                lastPushResult = null,
                isPushingScan = false,
            )
        }
    }

    fun selectScanRecord(record: FfiScanRecord) {
        _uiState.update {
            it.copy(
                isScanPaused = true,
                lastScanRecord = record,
                lastScanIsDuplicate = false,
                lastPushResult = null,
            )
        }
    }

    fun retryPush(record: FfiScanRecord) {
        val hotelId = _uiState.value.selectedHotelId
        if (hotelId.isBlank()) {
            _uiState.update { it.copy(toastMessage = "Chưa chọn khách sạn để gửi dữ liệu.") }
            return
        }
        viewModelScope.launch {
            pushScanRecordInternal(hotelId, record)
        }
    }

    private suspend fun pushScanRecordInternal(hotelId: String, record: FfiScanRecord) {
        _uiState.update { it.copy(isPushingScan = true) }
        try {
            val pushResult = withContext(Dispatchers.IO) {
                engine.scanPushRecord(hotelId, record)
            }
            _uiState.update {
                it.copy(
                    isPushingScan = false,
                    lastPushResult = pushResult,
                    toastMessage = when {
                        pushResult.delivered -> "Đã gửi tới máy tính lễ tân"
                        pushResult.isAuthExpired -> "Phiên đăng nhập đã hết hạn, vui lòng đăng nhập lại"
                        !pushResult.errorMessage.isNullOrBlank() -> pushResult.errorMessage
                        !pushResult.reason.isNullOrBlank() -> pushResult.reason
                        else -> "Chưa có màn hình check-in nào đang mở"
                    },
                )
            }
        } catch (e: Exception) {
            _uiState.update {
                it.copy(
                    isPushingScan = false,
                    toastMessage = formatError(e),
                )
            }
        }
    }

    fun loadRecentScans() {
        viewModelScope.launch {
            runCatching {
                withContext(Dispatchers.IO) {
                    engine.scanGetRecent(40u)
                }
            }.onSuccess { records ->
                _uiState.update { it.copy(recentScans = records) }
            }
        }
    }

    fun deleteScanRecord(recordId: Long) {
        viewModelScope.launch {
            runCatching {
                withContext(Dispatchers.IO) {
                    engine.scanDeleteRecord(recordId)
                }
            }.onSuccess {
                loadRecentScans()
                _uiState.update { state ->
                    val clearedCurrent = if (state.lastScanRecord?.id == recordId) null else state.lastScanRecord
                    state.copy(
                        lastScanRecord = clearedCurrent,
                        toastMessage = "Đã xóa bản ghi quét",
                    )
                }
            }.onFailure { err ->
                _uiState.update { it.copy(toastMessage = formatError(err)) }
            }
        }
    }

    fun selectHotel(hotelId: String) {
        if (hotelId.isBlank() || hotelId == _uiState.value.selectedHotelId) return
        val hotelName = _uiState.value.scanHotels.firstOrNull { it.id == hotelId }?.name.orEmpty()
        _uiState.update { state ->
            state.copy(
                selectedHotelId = hotelId,
                account = state.account?.copy(
                    hotelId = hotelId,
                    hotelName = hotelName.ifBlank { state.account.hotelName },
                ),
            )
        }
        refreshIntakeStatus()
    }

    fun refreshIntakeStatus() {
        val hotelId = _uiState.value.selectedHotelId
        if (hotelId.isBlank()) return
        viewModelScope.launch {
            runCatching {
                withContext(Dispatchers.IO) {
                    engine.scanGetIntakeStatus(hotelId)
                }
            }.onSuccess { statusJson ->
                val summary = parseIntakeStatus(statusJson)
                _uiState.update {
                    it.copy(
                        intakeStatusJson = statusJson,
                        intakeStatus = summary,
                    )
                }
            }
        }
    }

    fun exportExcel(context: Context) {
        viewModelScope.launch {
            try {
                val exportDir = File(context.cacheDir, "updates").apply { mkdirs() }
                val exportedPath = withContext(Dispatchers.IO) {
                    engine.scanExportExcel(exportDir.absolutePath)
                }
                val exportedFile = File(exportedPath)
                if (!exportedFile.exists()) {
                    _uiState.update { it.copy(toastMessage = "Không tìm thấy tệp Excel sau khi xuất.") }
                    return@launch
                }
                val uri = FileProvider.getUriForFile(
                    context,
                    "${context.packageName}.update.fileprovider",
                    exportedFile,
                )
                val shareIntent = Intent(Intent.ACTION_SEND).apply {
                    type = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"
                    putExtra(Intent.EXTRA_STREAM, uri)
                    putExtra(Intent.EXTRA_SUBJECT, "Lịch sử quét VietSage")
                    addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                }
                val chooser = Intent.createChooser(shareIntent, "Chia sẻ tệp Excel").apply {
                    addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                }
                context.startActivity(chooser)
                _uiState.update { it.copy(toastMessage = "Đã xuất tệp Excel thành công") }
            } catch (e: Exception) {
                _uiState.update { it.copy(toastMessage = formatError(e)) }
            }
        }
    }

    // -------------------------------------------------------------------------
    // BuongPhong Module
    // -------------------------------------------------------------------------

    fun loadRooms(statusFilter: String? = _uiState.value.selectedRoomStatusFilter) {
        val hotelId = _uiState.value.selectedHotelId
        if (hotelId.isBlank()) return
        viewModelScope.launch {
            _uiState.update {
                it.copy(
                    selectedRoomStatusFilter = statusFilter,
                    isLoadingRooms = true,
                    errorMessage = null,
                )
            }
            try {
                val rawJson = withContext(Dispatchers.IO) {
                    engine.bpGetRooms(hotelId, statusFilter)
                }
                val parsed = parseRooms(rawJson)
                _uiState.update { state ->
                    val updatedSelected = state.selectedRoom?.let { current ->
                        parsed.firstOrNull { it.id == current.id } ?: current
                    }
                    state.copy(
                        rooms = parsed,
                        roomsRawJson = rawJson,
                        selectedRoom = updatedSelected,
                        isLoadingRooms = false,
                    )
                }
            } catch (e: Exception) {
                _uiState.update {
                    it.copy(
                        isLoadingRooms = false,
                        toastMessage = formatError(e),
                    )
                }
            }
        }
    }

    fun onQrRoomScanned(rawQr: String) {
        val trimmed = rawQr.trim()
        if (trimmed.isEmpty()) return

        viewModelScope.launch {
            try {
                val localMatch = withContext(Dispatchers.Default) {
                    ffiMatchRoomQr(trimmed, _uiState.value.roomsRawJson)
                }
                if (!localMatch.isNullOrBlank()) {
                    beepPlayer.playBeep(vibrate = true)
                    openRoomDetail(localMatch)
                    return@launch
                }

                // Also allow matching by room code directly if user typed "101"
                val codeMatch = _uiState.value.rooms.firstOrNull { room ->
                    room.code.equals(trimmed, ignoreCase = true) ||
                        room.name.equals(trimmed, ignoreCase = true)
                }
                if (codeMatch != null) {
                    openRoomDetail(codeMatch.rawJson)
                    return@launch
                }

                val token = ffiExtractQrToken(trimmed) ?: trimmed
                val fetchedRoomJson = withContext(Dispatchers.IO) {
                    engine.bpGetRoomByQr(token)
                }
                beepPlayer.playBeep(vibrate = true)
                openRoomDetail(fetchedRoomJson)
            } catch (e: Exception) {
                _uiState.update { it.copy(toastMessage = formatError(e)) }
            }
        }
    }

    fun openRoomDetail(roomJson: String) {
        val room = parseSingleRoom(roomJson)
        if (room == null) {
            _uiState.update { it.copy(toastMessage = "Không thể đọc thông tin phòng.") }
            return
        }
        _uiState.update {
            it.copy(
                selectedRoom = room,
                selectedRoomTasks = emptyList(),
                isLoadingRoomTasks = true,
            )
        }
        loadTasksForRoom(room.id)
    }

    fun closeRoomDetail() {
        _uiState.update {
            it.copy(
                selectedRoom = null,
                selectedRoomTasks = emptyList(),
                isLoadingRoomTasks = false,
            )
        }
    }

    private fun loadTasksForRoom(roomId: String) {
        val hotelId = _uiState.value.selectedHotelId
        if (hotelId.isBlank() || roomId.isBlank()) {
            _uiState.update { it.copy(isLoadingRoomTasks = false) }
            return
        }
        viewModelScope.launch {
            _uiState.update { it.copy(isLoadingRoomTasks = true) }
            try {
                val rawTasks = withContext(Dispatchers.IO) {
                    engine.bpGetTasks(hotelId, roomId)
                }
                val tasks = parseTasks(rawTasks)
                _uiState.update {
                    it.copy(
                        selectedRoomTasks = tasks,
                        isLoadingRoomTasks = false,
                    )
                }
            } catch (e: Exception) {
                _uiState.update {
                    it.copy(
                        isLoadingRoomTasks = false,
                        toastMessage = formatError(e),
                    )
                }
            }
        }
    }

    fun markRoomReady(roomId: String) {
        val hotelId = _uiState.value.selectedHotelId
        if (hotelId.isBlank() || roomId.isBlank()) return
        viewModelScope.launch {
            _uiState.update { it.copy(isMutatingRoom = true) }
            try {
                val updatedJson = withContext(Dispatchers.IO) {
                    engine.bpMarkRoomReady(hotelId, roomId)
                }
                val updatedRoom = parseSingleRoom(updatedJson)
                _uiState.update { state ->
                    state.copy(
                        isMutatingRoom = false,
                        selectedRoom = updatedRoom ?: state.selectedRoom,
                        toastMessage = "Đã đánh dấu phòng sẵn sàng",
                    )
                }
                loadRooms()
                loadTasksForRoom(roomId)
            } catch (e: Exception) {
                _uiState.update {
                    it.copy(
                        isMutatingRoom = false,
                        toastMessage = formatError(e),
                    )
                }
            }
        }
    }

    fun recleanRoom(roomId: String, reason: String?) {
        val hotelId = _uiState.value.selectedHotelId
        if (hotelId.isBlank() || roomId.isBlank()) return
        viewModelScope.launch {
            _uiState.update { it.copy(isMutatingRoom = true) }
            try {
                val updatedJson = withContext(Dispatchers.IO) {
                    engine.bpRecleanRoom(hotelId, roomId, reason?.trim()?.takeIf { it.isNotEmpty() })
                }
                val updatedRoom = parseSingleRoom(updatedJson)
                _uiState.update { state ->
                    state.copy(
                        isMutatingRoom = false,
                        selectedRoom = updatedRoom ?: state.selectedRoom,
                        toastMessage = "Đã gửi yêu cầu dọn lại phòng",
                    )
                }
                loadRooms()
                loadTasksForRoom(roomId)
            } catch (e: Exception) {
                _uiState.update {
                    it.copy(
                        isMutatingRoom = false,
                        toastMessage = formatError(e),
                    )
                }
            }
        }
    }

    fun performTaskAction(taskId: String, action: String) {
        val hotelId = _uiState.value.selectedHotelId
        val currentRoomId = _uiState.value.selectedRoom?.id
        if (hotelId.isBlank() || taskId.isBlank()) return
        viewModelScope.launch {
            _uiState.update { it.copy(isMutatingRoom = true) }
            try {
                withContext(Dispatchers.IO) {
                    engine.bpTaskAction(hotelId, taskId, action)
                }
                _uiState.update {
                    it.copy(
                        isMutatingRoom = false,
                        toastMessage = "Đã cập nhật trạng thái công việc",
                    )
                }
                if (!currentRoomId.isNullOrBlank()) {
                    loadTasksForRoom(currentRoomId)
                }
                loadRooms()
            } catch (e: Exception) {
                _uiState.update {
                    it.copy(
                        isMutatingRoom = false,
                        toastMessage = formatError(e),
                    )
                }
            }
        }
    }

    fun connectRealtime() {
        val hotelId = _uiState.value.selectedHotelId
        if (hotelId.isBlank()) return
        viewModelScope.launch {
            runCatching {
                withContext(Dispatchers.IO) {
                    engine.bpGetRealtimeConfig(hotelId)
                }
            }.onSuccess { configJson ->
                val obj = runCatching { JSONObject(configJson) }.getOrNull() ?: return@onSuccess
                val baseUrl = firstNonBlank(
                    obj.optString("baseUrl"),
                    obj.optString("base_url"),
                    obj.optString("socketUrl"),
                    obj.optString("socket_url"),
                    obj.optString("url"),
                )
                val ticket = firstNonBlank(
                    obj.optString("ticket"),
                    obj.optString("token"),
                    obj.optString("realtimeTicket"),
                    obj.optString("realtime_ticket"),
                )
                if (baseUrl.isNotBlank() && ticket.isNotBlank()) {
                    realtimeSocketManager.connect(
                        baseUrl = baseUrl,
                        ticket = ticket,
                        onEvent = { scheduleRealtimeRefresh() },
                        onError = null,
                    )
                }
            }
        }
    }

    private fun scheduleRealtimeRefresh() {
        realtimeRefreshJob?.cancel()
        realtimeRefreshJob = viewModelScope.launch {
            delay(500L)
            if (_uiState.value.activeModule == MODULE_BUONG_PHONG) {
                loadRooms()
                _uiState.value.selectedRoom?.id?.let { roomId ->
                    loadTasksForRoom(roomId)
                }
            }
        }
    }

    fun handleDeepLink(url: String) {
        val trimmed = url.trim()
        if (trimmed.isEmpty()) return
        if (_uiState.value.activeModule == MODULE_BUONG_PHONG) {
            onQrRoomScanned(trimmed)
        } else {
            _uiState.update { it.copy(pendingDeepLinkUrl = trimmed) }
        }
    }

    private fun consumePendingDeepLinkIfReady() {
        val pending = _uiState.value.pendingDeepLinkUrl
        if (!pending.isNullOrBlank() && _uiState.value.activeModule == MODULE_BUONG_PHONG) {
            _uiState.update { it.copy(pendingDeepLinkUrl = null) }
            onQrRoomScanned(pending)
        }
    }

    // -------------------------------------------------------------------------
    // Auto-Update
    // -------------------------------------------------------------------------

    fun checkForUpdate(silentIfLatest: Boolean = true) {
        if (_uiState.value.isCheckingUpdate) return
        viewModelScope.launch {
            _uiState.update { it.copy(isCheckingUpdate = true, updateError = null) }
            try {
                val result = withContext(Dispatchers.IO) {
                    engine.checkForUpdate(BuildConfig.VERSION_NAME, BuildConfig.VERSION_CODE)
                }
                if (result.updateAvailable && !result.apkUrl.isNullOrBlank()) {
                    _uiState.update {
                        it.copy(
                            isCheckingUpdate = false,
                            updateCheck = result,
                            showUpdateDialog = true,
                            updateError = null,
                        )
                    }
                } else {
                    _uiState.update {
                        it.copy(
                            isCheckingUpdate = false,
                            updateCheck = result,
                            toastMessage = if (silentIfLatest) {
                                it.toastMessage
                            } else {
                                "Bạn đang dùng phiên bản mới nhất (${BuildConfig.VERSION_NAME})"
                            },
                        )
                    }
                }
            } catch (e: Exception) {
                _uiState.update {
                    it.copy(
                        isCheckingUpdate = false,
                        toastMessage = if (silentIfLatest) it.toastMessage else formatError(e),
                    )
                }
            }
        }
    }

    fun dismissUpdateDialog() {
        if (_uiState.value.isDownloadingUpdate) return
        _uiState.update { it.copy(showUpdateDialog = false, updateError = null) }
    }

    fun downloadAndInstallUpdate(context: Context) {
        val update = _uiState.value.updateCheck ?: return
        val apkUrl = update.apkUrl
        if (apkUrl.isNullOrBlank()) {
            _uiState.update { it.copy(updateError = "Không tìm thấy liên kết tải gói cài đặt.") }
            return
        }

        if (!ApkInstaller.canInstallPackages(context)) {
            ApkInstaller.openInstallPermissionSettings(context)
            _uiState.update {
                it.copy(
                    updateError = "Vui lòng bật quyền 'Cài đặt ứng dụng không xác định' cho VietSage rồi bấm Cài đặt lại.",
                )
            }
            return
        }

        val existingPath = _uiState.value.downloadedApkPath
        if (!existingPath.isNullOrBlank() && File(existingPath).exists()) {
            val installRes = ApkInstaller.installApk(context, existingPath)
            installRes.onFailure { err ->
                _uiState.update { it.copy(updateError = formatError(err)) }
            }
            return
        }

        viewModelScope.launch {
            _uiState.update { it.copy(isDownloadingUpdate = true, updateError = null) }
            try {
                val destDir = File(context.cacheDir, "updates").apply { mkdirs() }
                val buildNum = update.remoteBuild ?: (BuildConfig.VERSION_CODE + 1)
                val apkPath = withContext(Dispatchers.IO) {
                    engine.downloadApk(apkUrl, buildNum, destDir.absolutePath)
                }
                _uiState.update {
                    it.copy(
                        isDownloadingUpdate = false,
                        downloadedApkPath = apkPath,
                    )
                }
                val installResult = ApkInstaller.installApk(context, apkPath)
                installResult.onFailure { err ->
                    _uiState.update { it.copy(updateError = formatError(err)) }
                }
            } catch (e: Exception) {
                _uiState.update {
                    it.copy(
                        isDownloadingUpdate = false,
                        updateError = formatError(e),
                    )
                }
            }
        }
    }

    fun clearError() {
        _uiState.update { it.copy(errorMessage = null) }
    }

    fun showToast(message: String) {
        if (message.isNotBlank()) {
            _uiState.update { it.copy(toastMessage = message) }
        }
    }

    fun clearToast() {
        _uiState.update { it.copy(toastMessage = null) }
    }

    override fun onCleared() {
        super.onCleared()
        realtimeRefreshJob?.cancel()
        realtimeSocketManager.disconnect()
        beepPlayer.close()
        runCatching { engine.close() }
    }

    // -------------------------------------------------------------------------
    // JSON & Session Helpers
    // -------------------------------------------------------------------------

    private fun applyScanSession(sessionJson: String, fallbackAccount: FfiAccountSummary?) {
        val root = runCatching { JSONObject(sessionJson) }.getOrNull()
        val hotels = parseScanHotels(root)
        val userObj = root?.optJSONObject("user") ?: root?.optJSONObject("account")

        val selectedId = firstNonBlank(
            root?.optString("selectedHotelId"),
            root?.optString("selected_hotel_id"),
            root?.optString("hotelId"),
            root?.optString("hotel_id"),
            fallbackAccount?.hotelId,
            hotels.firstOrNull()?.id,
        )
        val selectedName = firstNonBlank(
            hotels.firstOrNull { it.id == selectedId }?.name,
            root?.optString("hotelName"),
            root?.optString("hotel_name"),
            fallbackAccount?.hotelName,
        )

        val account = fallbackAccount?.copy(
            hotelId = selectedId.ifBlank { fallbackAccount.hotelId },
            hotelName = selectedName.ifBlank { fallbackAccount.hotelName },
        ) ?: FfiAccountSummary(
            module = MODULE_SCAN,
            email = firstNonBlank(
                userObj?.optString("email"),
                root?.optString("email"),
                sessionStorage.lastEmail,
            ),
            displayName = firstNonBlank(
                userObj?.optString("fullName"),
                userObj?.optString("full_name"),
                userObj?.optString("displayName"),
                userObj?.optString("name"),
                root?.optString("displayName"),
                sessionStorage.lastEmail,
            ),
            roleName = firstNonBlank(
                userObj?.optString("roleName"),
                userObj?.optString("role_name"),
                root?.optString("roleName"),
                "Lễ tân",
            ),
            roleCode = firstNonBlank(
                userObj?.optString("roleCode"),
                userObj?.optString("role_code"),
                root?.optString("roleCode"),
            ),
            hotelId = selectedId,
            hotelName = selectedName,
        )

        val effectiveHotels = if (hotels.isNotEmpty()) {
            hotels
        } else if (selectedId.isNotBlank()) {
            listOf(ScanHotelOption(id = selectedId, name = selectedName.ifBlank { "Khách sạn" }))
        } else {
            emptyList()
        }

        _uiState.update {
            it.copy(
                activeModule = MODULE_SCAN,
                account = account,
                scanHotels = effectiveHotels,
                selectedHotelId = selectedId,
            )
        }
    }

    private fun parseScanHotels(root: JSONObject?): List<ScanHotelOption> {
        if (root == null) return emptyList()
        val array = root.optJSONArray("hotels")
            ?: root.optJSONObject("context")?.optJSONArray("hotels")
            ?: root.optJSONObject("data")?.optJSONArray("hotels")
            ?: return emptyList()

        val result = mutableListOf<ScanHotelOption>()
        for (i in 0 until array.length()) {
            val item = array.optJSONObject(i) ?: continue
            val id = firstNonBlank(item.optString("id"), item.optString("hotelId"), item.optString("hotel_id"))
            if (id.isBlank()) continue
            val name = firstNonBlank(
                item.optString("name"),
                item.optString("hotelName"),
                item.optString("hotel_name"),
                id,
            )
            val code = firstNonBlank(item.optString("code"), item.optString("hotelCode"))
            val isOnline = item.optBoolean("isOnline", item.optBoolean("online", false))
            result.add(ScanHotelOption(id = id, name = name, code = code, isOnline = isOnline))
        }
        return result
    }

    private fun parseIntakeStatus(statusJson: String): IntakeStatusSummary {
        val obj = runCatching { JSONObject(statusJson) }.getOrNull() ?: return IntakeStatusSummary()
        val data = obj.optJSONObject("data") ?: obj
        val receivers = data.optInt(
            "activeReceivers",
            data.optInt("active_receivers", data.optInt("receiverCount", data.optInt("onlineCount", 0))),
        )
        val online = data.optBoolean(
            "online",
            data.optBoolean("isOnline", data.optBoolean("is_online", data.optBoolean("connected", receivers > 0))),
        )
        val targetLabel = firstNonBlank(
            data.optString("targetLabel"),
            data.optString("target_label"),
            data.optString("activeTargetLabel"),
        ).ifBlank { null }
        val message = firstNonBlank(
            data.optString("message"),
            data.optString("reason"),
        ).ifBlank { null }
        return IntakeStatusSummary(
            isOnline = online,
            activeReceivers = receivers,
            targetLabel = targetLabel,
            message = message,
        )
    }

    private fun parseBpAccount(
        profileJson: String,
        sessionJson: String,
        fallbackHotelId: String,
        fallbackEmail: String,
    ): FfiAccountSummary {
        val profileObj = runCatching { JSONObject(profileJson) }.getOrNull()
        val sessionObj = runCatching { JSONObject(sessionJson) }.getOrNull()
        val dataObj = profileObj?.optJSONObject("data") ?: profileObj
        val userObj = dataObj?.optJSONObject("user") ?: dataObj ?: sessionObj?.optJSONObject("user") ?: sessionObj
        val hotelObj = dataObj?.optJSONObject("hotel") ?: userObj?.optJSONObject("hotel")

        val hotelId = firstNonBlank(
            hotelObj?.optString("id"),
            dataObj?.optString("hotelId"),
            dataObj?.optString("hotel_id"),
            userObj?.optString("hotelId"),
            userObj?.optString("hotel_id"),
            sessionObj?.optString("hotelId"),
            sessionObj?.optString("hotel_id"),
            fallbackHotelId,
        )
        val hotelName = firstNonBlank(
            hotelObj?.optString("name"),
            dataObj?.optString("hotelName"),
            dataObj?.optString("hotel_name"),
            userObj?.optString("hotelName"),
            sessionObj?.optString("hotelName"),
            "Buồng phòng",
        )
        val email = firstNonBlank(
            userObj?.optString("email"),
            sessionObj?.optString("email"),
            fallbackEmail,
        )
        val displayName = firstNonBlank(
            userObj?.optString("fullName"),
            userObj?.optString("full_name"),
            userObj?.optString("displayName"),
            userObj?.optString("name"),
            email,
        )
        val roleName = firstNonBlank(
            userObj?.optString("roleName"),
            userObj?.optString("role_name"),
            "Buồng phòng",
        )
        val roleCode = firstNonBlank(
            userObj?.optString("roleCode"),
            userObj?.optString("role_code"),
        )
        return FfiAccountSummary(
            module = MODULE_BUONG_PHONG,
            email = email,
            displayName = displayName,
            roleName = roleName,
            roleCode = roleCode,
            hotelId = hotelId,
            hotelName = hotelName,
        )
    }

    private fun parseRooms(rawJson: String): List<RoomItem> {
        val trimmed = rawJson.trim()
        if (trimmed.isEmpty()) return emptyList()
        val array = if (trimmed.startsWith("[")) {
            runCatching { JSONArray(trimmed) }.getOrNull()
        } else {
            val obj = runCatching { JSONObject(trimmed) }.getOrNull()
            obj?.optJSONArray("rooms")
                ?: obj?.optJSONArray("items")
                ?: obj?.optJSONArray("data")
                ?: obj?.optJSONObject("data")?.optJSONArray("rooms")
                ?: obj?.optJSONObject("data")?.optJSONArray("items")
        } ?: return emptyList()

        val result = mutableListOf<RoomItem>()
        for (i in 0 until array.length()) {
            val obj = array.optJSONObject(i) ?: continue
            parseRoomObject(obj)?.let { result.add(it) }
        }
        return result
    }

    private fun parseSingleRoom(rawJson: String): RoomItem? {
        val obj = runCatching { JSONObject(rawJson) }.getOrNull() ?: return null
        val inner = obj.optJSONObject("room") ?: obj.optJSONObject("data") ?: obj
        return parseRoomObject(inner)
    }

    private fun parseRoomObject(obj: JSONObject): RoomItem? {
        val id = firstNonBlank(obj.optString("id"), obj.optString("roomId"), obj.optString("room_id"))
        if (id.isBlank()) return null
        val code = firstNonBlank(
            obj.optString("roomNumber"),
            obj.optString("room_number"),
            obj.optString("code"),
            obj.optString("number"),
            obj.optString("name"),
            id,
        )
        val name = firstNonBlank(obj.optString("name"), "Phòng $code")
        val floor = firstNonBlank(
            obj.optString("floor"),
            obj.optString("floorName"),
            obj.optString("floor_name"),
        )
        val roomTypeObj = obj.optJSONObject("roomType") ?: obj.optJSONObject("room_type")
        val roomType = firstNonBlank(
            roomTypeObj?.optString("name"),
            obj.optString("roomTypeName"),
            obj.optString("room_type_name"),
            obj.optString("category"),
        )
        val status = firstNonBlank(
            obj.optString("housekeepingStatus"),
            obj.optString("housekeeping_status"),
            obj.optString("cleaningStatus"),
            obj.optString("cleaning_status"),
            obj.optString("status"),
            "UNKNOWN",
        )
        val statusLabel = runCatching { ffiRoomStatusLabel(status) }.getOrElse { status }
        val qrCode = firstNonBlank(
            obj.optString("qrCode"),
            obj.optString("qr_code"),
            obj.optString("qrToken"),
            obj.optString("qr_token"),
        )
        val webUrl = firstNonBlank(
            obj.optString("webUrl"),
            obj.optString("web_url"),
            obj.optString("guestUrl"),
            obj.optString("guest_url"),
            obj.optString("qrUrl"),
            obj.optString("qr_url"),
        ).ifBlank {
            if (qrCode.startsWith("http://") || qrCode.startsWith("https://")) {
                qrCode
            } else if (qrCode.isNotBlank()) {
                "https://vietsage.com/g/$qrCode"
            } else {
                null
            }
        }
        val guestName = firstNonBlank(
            obj.optString("guestName"),
            obj.optString("guest_name"),
            obj.optJSONObject("currentBooking")?.optString("guestName"),
        ).ifBlank { null }
        val note = firstNonBlank(
            obj.optString("note"),
            obj.optString("housekeepingNote"),
            obj.optString("housekeeping_note"),
        ).ifBlank { null }

        return RoomItem(
            id = id,
            code = code,
            name = name,
            floor = floor,
            roomType = roomType,
            status = status,
            statusLabel = statusLabel,
            qrCode = qrCode,
            webUrl = webUrl,
            guestName = guestName,
            note = note,
            rawJson = obj.toString(),
        )
    }

    private fun parseTasks(rawJson: String): List<TaskItem> {
        val trimmed = rawJson.trim()
        if (trimmed.isEmpty()) return emptyList()
        val array = if (trimmed.startsWith("[")) {
            runCatching { JSONArray(trimmed) }.getOrNull()
        } else {
            val obj = runCatching { JSONObject(trimmed) }.getOrNull()
            obj?.optJSONArray("tasks")
                ?: obj?.optJSONArray("items")
                ?: obj?.optJSONArray("data")
                ?: obj?.optJSONObject("data")?.optJSONArray("tasks")
                ?: obj?.optJSONObject("data")?.optJSONArray("items")
        } ?: return emptyList()

        val result = mutableListOf<TaskItem>()
        for (i in 0 until array.length()) {
            val obj = array.optJSONObject(i) ?: continue
            val id = firstNonBlank(obj.optString("id"), obj.optString("taskId"), obj.optString("task_id"))
            if (id.isBlank()) continue
            val title = firstNonBlank(
                obj.optString("title"),
                obj.optString("name"),
                obj.optString("taskType"),
                obj.optString("type"),
                "Công việc buồng phòng",
            )
            val status = firstNonBlank(obj.optString("status"), "PENDING")
            val priority = firstNonBlank(obj.optString("priority"), "NORMAL")
            val roomId = firstNonBlank(obj.optString("roomId"), obj.optString("room_id"))
            val description = firstNonBlank(
                obj.optString("description"),
                obj.optString("note"),
                obj.optString("notes"),
            )
            val assigneeObj = obj.optJSONObject("assignee") ?: obj.optJSONObject("assignedTo")
            val assignedTo = firstNonBlank(
                assigneeObj?.optString("fullName"),
                assigneeObj?.optString("name"),
                obj.optString("assigneeName"),
                obj.optString("assigned_to_name"),
            ).ifBlank { null }
            result.add(
                TaskItem(
                    id = id,
                    title = title,
                    status = status,
                    priority = priority,
                    roomId = roomId,
                    description = description,
                    assignedTo = assignedTo,
                    rawJson = obj.toString(),
                )
            )
        }
        return result
    }

    private fun isAuthExpiredError(err: Throwable): Boolean {
        return when (err) {
            is FfiException.Api -> err.statusCode?.toInt() == 401
            else -> false
        }
    }

    private fun formatError(err: Throwable): String {
        val raw = when (err) {
            is FfiException.Api -> err.detail
            is FfiException.Network -> err.detail
            is FfiException.InvalidInput -> err.reason
            is FfiException.Internal -> err.detail
            is FfiException.InsecureApiUrl -> "Địa chỉ máy chủ không hợp lệ."
            else -> err.message
        }
        return raw?.trim()?.takeIf { it.isNotEmpty() } ?: "Đã xảy ra lỗi, vui lòng thử lại."
    }

    private fun extractUniffiField(raw: String?, prefix: String): String? {
        if (raw.isNullOrBlank()) return null
        val idx = raw.indexOf(prefix)
        return if (idx >= 0) raw.substring(idx + prefix.length).trim() else raw.trim()
    }

    private fun firstNonBlank(vararg values: String?): String {
        for (v in values) {
            val cleaned = v?.trim()
            if (!cleaned.isNullOrEmpty() && !cleaned.equals("null", ignoreCase = true)) {
                return cleaned
            }
        }
        return ""
    }

    private fun normalizeModule(raw: String?): String? {
        return when (raw?.trim()) {
            MODULE_SCAN -> MODULE_SCAN
            MODULE_BUONG_PHONG, "buong_phong" -> MODULE_BUONG_PHONG
            else -> null
        }
    }

    companion object {
        const val MODULE_SCAN = "scan"
        const val MODULE_BUONG_PHONG = "buongPhong"
    }
}
