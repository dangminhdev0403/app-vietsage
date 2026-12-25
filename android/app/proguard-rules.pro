# JNA (required by UniFFI Kotlin bindings)
-keep class com.sun.jna.** { *; }
-keepclassmembers class * extends com.sun.jna.** { *; }
-dontwarn com.sun.jna.**

# UniFFI generated Kotlin bindings
-keep class uniffi.** { *; }
-keepclassmembers class uniffi.** { *; }

# Google MLKit (Barcode Scanning & Text Recognition)
-keep class com.google.mlkit.** { *; }
-keepclassmembers class com.google.mlkit.** { *; }
-dontwarn com.google.mlkit.**

# Socket.IO & Engine.IO client
-keep class io.socket.** { *; }
-keepclassmembers class io.socket.** { *; }
-dontwarn io.socket.**
-dontwarn okhttp3.**
-dontwarn okio.**

# Kotlinx Serialization
-keepattributes *Annotation*, InnerClasses
-dontnote kotlinx.serialization.AnnotationsKt
-keepclassmembers class kotlinx.serialization.json.** {
    *** Companion;
}
-keepclasseswithmembers class kotlinx.serialization.json.** {
    kotlinx.serialization.KSerializer serializer(...);
}
-keep,includedescriptorclasses class com.example.vietsage_khachsan.**$$serializer { *; }
-keepclassmembers class com.example.vietsage_khachsan.** {
    *** Companion;
}
-keepclasseswithmembers class com.example.vietsage_khachsan.** {
    kotlinx.serialization.KSerializer serializer(...);
}
