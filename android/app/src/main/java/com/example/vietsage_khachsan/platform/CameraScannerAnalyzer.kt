package com.example.vietsage_khachsan.platform

import android.content.Context
import android.media.AudioManager
import android.media.AudioAttributes
import android.media.SoundPool
import android.media.ToneGenerator
import android.os.Build
import android.os.SystemClock
import android.os.VibrationEffect
import android.os.Vibrator
import android.os.VibratorManager
import androidx.annotation.OptIn
import androidx.camera.core.ExperimentalGetImage
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.ImageProxy
import com.example.vietsage_khachsan.R
import com.google.android.gms.tasks.Task
import com.google.android.gms.tasks.Tasks
import com.google.mlkit.vision.barcode.BarcodeScanner
import com.google.mlkit.vision.barcode.BarcodeScannerOptions
import com.google.mlkit.vision.barcode.BarcodeScanning
import com.google.mlkit.vision.barcode.common.Barcode
import com.google.mlkit.vision.common.InputImage
import com.google.mlkit.vision.text.Text
import com.google.mlkit.vision.text.TextRecognition
import com.google.mlkit.vision.text.TextRecognizer
import com.google.mlkit.vision.text.latin.TextRecognizerOptions
import java.io.Closeable
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicLong

data class ScanFrameResult(
    val barcodes: List<String>,
    val ocrText: String,
    val ocrLines: List<String>,
)

class CameraScannerAnalyzer(
    private val throttleMs: Long = 350L,
    private val enableBarcode: Boolean = true,
    private val enableOcr: Boolean = true,
    private val onResult: (ScanFrameResult) -> Unit,
    private val onError: ((Exception) -> Unit)? = null,
) : ImageAnalysis.Analyzer, Closeable {

    private val isProcessing = AtomicBoolean(false)
    private val isClosed = AtomicBoolean(false)
    private val lastProcessedAtMs = AtomicLong(0L)

    private val barcodeScanner: BarcodeScanner? = if (enableBarcode) {
        val options = BarcodeScannerOptions.Builder()
            .setBarcodeFormats(
                Barcode.FORMAT_QR_CODE,
                Barcode.FORMAT_CODE_128,
                Barcode.FORMAT_PDF417,
                Barcode.FORMAT_AZTEC,
                Barcode.FORMAT_DATA_MATRIX
            )
            .build()
        BarcodeScanning.getClient(options)
    } else {
        null
    }

    private val textRecognizer: TextRecognizer? = if (enableOcr) {
        TextRecognition.getClient(TextRecognizerOptions.DEFAULT_OPTIONS)
    } else {
        null
    }

    @OptIn(ExperimentalGetImage::class)
    override fun analyze(imageProxy: ImageProxy) {
        if (isClosed.get()) {
            imageProxy.close()
            return
        }

        val now = SystemClock.elapsedRealtime()
        if (now - lastProcessedAtMs.get() < throttleMs || !isProcessing.compareAndSet(false, true)) {
            imageProxy.close()
            return
        }

        val mediaImage = imageProxy.image
        if (mediaImage == null) {
            isProcessing.set(false)
            imageProxy.close()
            return
        }

        lastProcessedAtMs.set(now)
        val inputImage = InputImage.fromMediaImage(mediaImage, imageProxy.imageInfo.rotationDegrees)

        val barcodeTask: Task<List<Barcode>>? = barcodeScanner?.process(inputImage)
        val textTask: Task<Text>? = textRecognizer?.process(inputImage)

        val activeTasks = listOfNotNull(barcodeTask, textTask)
        if (activeTasks.isEmpty()) {
            isProcessing.set(false)
            imageProxy.close()
            return
        }

        Tasks.whenAllComplete(activeTasks)
            .addOnCompleteListener {
                try {
                    val barcodes = if (barcodeTask != null && barcodeTask.isSuccessful) {
                        barcodeTask.result.orEmpty()
                            .mapNotNull { it.rawValue?.trim() }
                            .filter { it.isNotEmpty() }
                            .distinct()
                    } else {
                        barcodeTask?.exception?.let { onError?.invoke(it) }
                        emptyList()
                    }

                    val recognizedText = if (textTask != null && textTask.isSuccessful) {
                        textTask.result
                    } else {
                        textTask?.exception?.let { onError?.invoke(it) }
                        null
                    }

                    val ocrText = recognizedText?.text?.trim().orEmpty()
                    val ocrLines = recognizedText?.textBlocks
                        ?.flatMap { block -> block.lines.map { it.text.trim() } }
                        ?.filter { it.isNotEmpty() }
                        .orEmpty()

                    if (!isClosed.get() && (barcodes.isNotEmpty() || ocrText.isNotEmpty())) {
                        onResult(
                            ScanFrameResult(
                                barcodes = barcodes,
                                ocrText = ocrText,
                                ocrLines = ocrLines,
                            )
                        )
                    }
                } finally {
                    isProcessing.set(false)
                    imageProxy.close()
                }
            }
    }

    override fun close() {
        if (isClosed.compareAndSet(false, true)) {
            runCatching { barcodeScanner?.close() }
            runCatching { textRecognizer?.close() }
        }
    }
}

class ScanBeepPlayer(context: Context) : Closeable {
    private val appContext = context.applicationContext
    private val soundPool: SoundPool
    private var beepSoundId: Int = 0
    private val toneGenerator = runCatching {
        ToneGenerator(AudioManager.STREAM_NOTIFICATION, 100)
    }.getOrNull()
    @Volatile
    private var isLoaded: Boolean = false

    init {
        val attributes = AudioAttributes.Builder()
            .setUsage(AudioAttributes.USAGE_ASSISTANCE_SONIFICATION)
            .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
            .build()
        soundPool = SoundPool.Builder()
            .setMaxStreams(2)
            .setAudioAttributes(attributes)
            .build()
        soundPool.setOnLoadCompleteListener { _, sampleId, status ->
            if (status == 0 && sampleId == beepSoundId) {
                isLoaded = true
            }
        }
        beepSoundId = soundPool.load(appContext, R.raw.beep, 1)
    }

    fun playBeep(vibrate: Boolean = true) {
        if (isLoaded && beepSoundId != 0) {
            soundPool.play(beepSoundId, 1f, 1f, 1, 0, 1f)
        } else {
            // SoundPool.load is asynchronous; use the platform tone immediately
            // so the first successful scan never appears to hang silently.
            runCatching {
                toneGenerator?.startTone(ToneGenerator.TONE_PROP_BEEP, 120)
            }
        }
        if (vibrate) {
            triggerHaptic()
        }
    }

    private fun triggerHaptic() {
        runCatching {
            val vibrator = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                val manager = appContext.getSystemService(Context.VIBRATOR_MANAGER_SERVICE) as? VibratorManager
                manager?.defaultVibrator
            } else {
                @Suppress("DEPRECATION")
                appContext.getSystemService(Context.VIBRATOR_SERVICE) as? Vibrator
            }
            if (vibrator?.hasVibrator() == true) {
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                    vibrator.vibrate(VibrationEffect.createOneShot(60L, VibrationEffect.DEFAULT_AMPLITUDE))
                } else {
                    @Suppress("DEPRECATION")
                    vibrator.vibrate(60L)
                }
            }
        }
    }

    override fun close() {
        runCatching { soundPool.release() }
        runCatching { toneGenerator?.release() }
    }
}
