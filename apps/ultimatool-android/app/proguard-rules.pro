# Keep @JavascriptInterface methods for the embedded Linux WebView bridge
-keepclassmembers class * {
    @android.webkit.JavascriptInterface <methods>;
}
-keepattributes *Annotation*
-keep class dev.ultimatool.android.linux.LinuxJavascriptInterface { *; }
