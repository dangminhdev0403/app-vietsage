package com.example.vietsage_khachsan.platform

import android.content.Context
import android.content.SharedPreferences
import androidx.security.crypto.EncryptedSharedPreferences
import androidx.security.crypto.MasterKey

class SessionStorage(context: Context) {
    private val appContext = context.applicationContext
    private val prefs: SharedPreferences = createEncryptedPrefs(appContext)

    var activeModule: String?
        get() = prefs.getString(KEY_ACTIVE_MODULE, null)
        set(value) = putOrRemove(KEY_ACTIVE_MODULE, value)

    var lastEmail: String?
        get() = prefs.getString(KEY_LAST_EMAIL, null)
        set(value) = putOrRemove(KEY_LAST_EMAIL, value)

    var scanSessionJson: String?
        get() = prefs.getString(KEY_SCAN_SESSION_JSON, null)
        set(value) = putOrRemove(KEY_SCAN_SESSION_JSON, value)

    var bpSessionJson: String?
        get() = prefs.getString(KEY_BP_SESSION_JSON, null)
        set(value) = putOrRemove(KEY_BP_SESSION_JSON, value)

    var bpHotelId: String?
        get() = prefs.getString(KEY_BP_HOTEL_ID, null)
        set(value) = putOrRemove(KEY_BP_HOTEL_ID, value)

    fun clearScanSession() {
        prefs.edit().remove(KEY_SCAN_SESSION_JSON).apply()
    }

    fun clearBpSession() {
        prefs.edit()
            .remove(KEY_BP_SESSION_JSON)
            .remove(KEY_BP_HOTEL_ID)
            .apply()
    }

    fun clearAllSessions() {
        prefs.edit()
            .remove(KEY_ACTIVE_MODULE)
            .remove(KEY_SCAN_SESSION_JSON)
            .remove(KEY_BP_SESSION_JSON)
            .remove(KEY_BP_HOTEL_ID)
            .apply()
    }

    fun clearAll() {
        prefs.edit().clear().apply()
    }

    private fun putOrRemove(key: String, value: String?) {
        val editor = prefs.edit()
        if (value.isNullOrBlank()) {
            editor.remove(key)
        } else {
            editor.putString(key, value)
        }
        editor.apply()
    }

    companion object {
        private const val PREFS_FILE_NAME = "vietsage_secure_session"

        const val KEY_ACTIVE_MODULE = "active_module"
        const val KEY_LAST_EMAIL = "last_email"
        const val KEY_SCAN_SESSION_JSON = "scan_session_json"
        const val KEY_BP_SESSION_JSON = "bp_session_json"
        const val KEY_BP_HOTEL_ID = "bp_hotel_id"

        private fun createEncryptedPrefs(context: Context): SharedPreferences {
            return try {
                openEncryptedPrefs(context)
            } catch (_: Exception) {
                // Recover from corrupted Android Keystore state after backup/restore
                context.deleteSharedPreferences(PREFS_FILE_NAME)
                try {
                    openEncryptedPrefs(context)
                } catch (_: Exception) {
                    context.getSharedPreferences(PREFS_FILE_NAME, Context.MODE_PRIVATE)
                }
            }
        }

        private fun openEncryptedPrefs(context: Context): SharedPreferences {
            val masterKey = MasterKey.Builder(context)
                .setKeyScheme(MasterKey.KeyScheme.AES256_GCM)
                .build()
            return EncryptedSharedPreferences.create(
                context,
                PREFS_FILE_NAME,
                masterKey,
                EncryptedSharedPreferences.PrefKeyEncryptionScheme.AES256_SIV,
                EncryptedSharedPreferences.PrefValueEncryptionScheme.AES256_GCM
            )
        }
    }
}
