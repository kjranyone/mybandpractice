# What the native side looks up by name or through reflection stays as it is.

# The Kotlin bindings in core/mbp_ffi.kt come from uniffi-bindgen (build-android.ps1).
# JNA finds their native functions through the names of the interface's methods and reads
# the fields of the Structure classes.
-keep class com.donoy.mybandpractice.v2.core.** { *; }

# JNA maps Java methods onto library symbols and inspects structures by reflection.
-keep class com.sun.jna.** { *; }
-keepclassmembers class * extends com.sun.jna.Structure { <fields>; }
-keepclassmembers class * implements com.sun.jna.Callback { <methods>; }
-dontwarn java.awt.**
-dontwarn com.sun.jna.platform.**

# libwebrtc calls back into these classes from C++ by name.
-keep class org.webrtc.** { *; }

# The two JNI functions of the hot path are found by their names.
-keep class com.donoy.mybandpractice.v2.NativeAudio { *; }
