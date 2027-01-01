# The shared object exports Java_app_crosswave_Native_* by name.
-keep class app.crosswave.Native { native <methods>; }
-keepnames class app.crosswave.MainActivity
