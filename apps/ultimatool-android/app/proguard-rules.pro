# Keep @JavascriptInterface methods for the embedded Linux WebView bridge
-keepclassmembers class * {
    @android.webkit.JavascriptInterface <methods>;
}
-keepattributes *Annotation*
-keep class dev.ultimatool.android.linux.LinuxJavascriptInterface { *; }

# Keep ZXing QR scanner activities and camera helpers under R8
-keep class com.journeyapps.barcodescanner.** { *; }
-keep class com.google.zxing.** { *; }
