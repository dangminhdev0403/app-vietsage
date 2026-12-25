package com.example.vietsage_khachsan.platform

import io.socket.client.IO
import io.socket.client.Socket
import io.socket.engineio.client.transports.Polling
import io.socket.engineio.client.transports.WebSocket
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import org.json.JSONArray
import org.json.JSONObject

enum class RealtimeConnectionState {
    DISCONNECTED,
    CONNECTING,
    CONNECTED,
    ERROR,
}

data class RealtimeEvent(
    val eventName: String,
    val payloadJson: String,
)

class RealtimeSocketManager {
    private val _connectionState = MutableStateFlow(RealtimeConnectionState.DISCONNECTED)
    val connectionState: StateFlow<RealtimeConnectionState> = _connectionState.asStateFlow()

    private var socket: Socket? = null

    @Synchronized
    fun connect(
        baseUrl: String,
        ticket: String,
        onEvent: (RealtimeEvent) -> Unit,
        onError: ((String) -> Unit)? = null,
        extraEvents: List<String> = emptyList(),
    ) {
        disconnect()

        val normalizedBase = baseUrl.trim().trimEnd('/')
        if (normalizedBase.isEmpty() || ticket.isBlank()) {
            _connectionState.value = RealtimeConnectionState.ERROR
            onError?.invoke("Missing realtime baseUrl or ticket")
            return
        }

        val endpoint = "$normalizedBase$NAMESPACE"
        val options = IO.Options.builder()
            .setTransports(arrayOf(WebSocket.NAME, Polling.NAME))
            .setAuth(
                mapOf(
                    "mode" to "owner",
                    "ticket" to ticket,
                )
            )
            .setReconnection(true)
            .setReconnectionAttempts(Int.MAX_VALUE)
            .setReconnectionDelay(1_500L)
            .setReconnectionDelayMax(10_000L)
            .setForceNew(true)
            .build()

        val client = try {
            IO.socket(endpoint, options)
        } catch (e: Exception) {
            _connectionState.value = RealtimeConnectionState.ERROR
            onError?.invoke(e.message ?: "Failed to initialize Socket.IO client")
            return
        }

        _connectionState.value = RealtimeConnectionState.CONNECTING

        client.on(Socket.EVENT_CONNECT) {
            _connectionState.value = RealtimeConnectionState.CONNECTED
        }

        client.on(Socket.EVENT_DISCONNECT) {
            _connectionState.value = RealtimeConnectionState.DISCONNECTED
        }

        client.on(Socket.EVENT_CONNECT_ERROR) { args ->
            _connectionState.value = RealtimeConnectionState.ERROR
            val message = args.firstOrNull()?.toString() ?: "Realtime connection error"
            onError?.invoke(message)
        }

        val subscribedEvents = (DEFAULT_EVENTS + extraEvents).distinct()
        subscribedEvents.forEach { eventName ->
            client.on(eventName) { args ->
                val payload = serializeArgs(args)
                onEvent(RealtimeEvent(eventName = eventName, payloadJson = payload))
            }
        }

        socket = client
        client.connect()
    }

    @Synchronized
    fun disconnect() {
        socket?.let { client ->
            runCatching {
                client.off()
                client.disconnect()
                client.close()
            }
        }
        socket = null
        _connectionState.value = RealtimeConnectionState.DISCONNECTED
    }

    private fun serializeArgs(args: Array<out Any?>): String {
        if (args.isEmpty()) return "{}"
        val first = args[0]
        return when (first) {
            is JSONObject -> first.toString()
            is JSONArray -> first.toString()
            is String -> first
            null -> "{}"
            else -> first.toString()
        }
    }

    companion object {
        const val NAMESPACE = "/request-realtime"

        val DEFAULT_EVENTS = listOf(
            "room.updated",
            "room:updated",
            "housekeeping.updated",
            "housekeeping:updated",
            "task.updated",
            "task:updated",
            "guest_request.created",
            "guest_request.updated",
            "request.created",
            "request.updated",
            "booking.updated",
        )
    }
}
