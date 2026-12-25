package com.example.vietsage_khachsan.platform

import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.media.MediaScannerConnection
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.provider.MediaStore
import android.provider.Settings
import androidx.core.content.FileProvider
import java.io.File
import java.io.FileInputStream
import java.io.FileOutputStream

object ApkInstaller {
    private const val GALLERY_ALBUM = "VietSageScan"

    fun canInstallPackages(context: Context): Boolean {
        return Build.VERSION.SDK_INT < Build.VERSION_CODES.O ||
            context.packageManager.canRequestPackageInstalls()
    }

    fun openInstallPermissionSettings(context: Context) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            val intent = Intent(
                Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
                Uri.parse("package:${context.packageName}")
            ).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            context.startActivity(intent)
        }
    }

    fun installApk(context: Context, filePath: String): Result<Unit> {
        if (filePath.isBlank()) {
            return Result.failure(IllegalArgumentException("filePath is required"))
        }
        val apkFile = File(filePath)
        if (!apkFile.exists()) {
            return Result.failure(IllegalStateException("APK file not found: $filePath"))
        }
        return runCatching {
            val apkUri = FileProvider.getUriForFile(
                context,
                "${context.packageName}.update.fileprovider",
                apkFile
            )
            val installIntent = Intent(Intent.ACTION_VIEW).apply {
                setDataAndType(apkUri, "application/vnd.android.package-archive")
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            }
            context.startActivity(installIntent)
        }
    }

    fun saveImageToGallery(
        context: Context,
        srcPath: String,
        fileName: String = "VietSageScan_${System.currentTimeMillis()}.jpg",
    ): Result<String> {
        if (srcPath.isBlank()) {
            return Result.failure(IllegalArgumentException("Đường dẫn ảnh trống"))
        }
        val srcFile = File(srcPath)
        if (!srcFile.exists()) {
            return Result.failure(IllegalStateException("Không tìm thấy file ảnh"))
        }
        return runCatching {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                val relativePath = "${Environment.DIRECTORY_DCIM}/$GALLERY_ALBUM"
                val values = ContentValues().apply {
                    put(MediaStore.Images.Media.DISPLAY_NAME, fileName)
                    put(MediaStore.Images.Media.MIME_TYPE, "image/jpeg")
                    put(MediaStore.Images.Media.RELATIVE_PATH, relativePath)
                    put(MediaStore.Images.Media.IS_PENDING, 1)
                }
                val resolver = context.contentResolver
                val uri = resolver.insert(MediaStore.Images.Media.EXTERNAL_CONTENT_URI, values)
                    ?: throw IllegalStateException("Không thể tạo file trong Thư viện ảnh")

                try {
                    resolver.openOutputStream(uri)?.use { out ->
                        FileInputStream(srcFile).use { input ->
                            input.copyTo(out)
                        }
                    } ?: throw IllegalStateException("Không thể ghi dữ liệu ảnh")

                    values.clear()
                    values.put(MediaStore.Images.Media.IS_PENDING, 0)
                    resolver.update(uri, values, null, null)
                    "$relativePath/$fileName"
                } catch (e: Exception) {
                    resolver.delete(uri, null, null)
                    throw e
                }
            } else {
                val baseDir = context.getExternalFilesDir(Environment.DIRECTORY_DCIM)
                    ?: context.filesDir
                val albumDir = File(baseDir, GALLERY_ALBUM)
                if (!albumDir.exists()) albumDir.mkdirs()
                val destFile = File(albumDir, fileName)
                FileInputStream(srcFile).use { input ->
                    FileOutputStream(destFile).use { out ->
                        input.copyTo(out)
                    }
                }
                MediaScannerConnection.scanFile(
                    context,
                    arrayOf(destFile.absolutePath),
                    arrayOf("image/jpeg"),
                    null
                )
                destFile.absolutePath
            }
        }
    }
}
