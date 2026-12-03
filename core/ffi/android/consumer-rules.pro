# UniFFI's JNA bindings look classes and callbacks up by name.
-keep class com.sun.jna.** { *; }
-keep class * implements com.sun.jna.** { *; }
-keep class org.videolan.conic.core.** { *; }
