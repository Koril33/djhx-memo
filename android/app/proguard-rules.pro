# UniFFI generates typed JNA structures, method names and callbacks resolved at runtime.
# Structure.FieldOrder also refers to Kotlin fields by their original source names.
-keepattributes RuntimeVisibleAnnotations,RuntimeInvisibleAnnotations,AnnotationDefault,InnerClasses,EnclosingMethod,Signature
-keep class uniffi.djhx_memo_core.** { *; }
-keep interface uniffi.djhx_memo_core.** { *; }
-keep class com.sun.jna.** { *; }
-keep interface com.sun.jna.** { *; }

# JNA's desktop-only Native$AWT bridge has four signatures referencing Java SE.
# The Android binding never calls this bridge. Keep diagnostics for all other missing classes.
-dontwarn java.awt.Component
-dontwarn java.awt.GraphicsEnvironment
-dontwarn java.awt.HeadlessException
-dontwarn java.awt.Window

# Restore persisted jobs by class name even after optimizing a release.
-keep class app.djhx.memo.** extends androidx.work.ListenableWorker { public <init>(...); }
