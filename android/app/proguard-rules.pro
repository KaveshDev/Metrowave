-keep class com.kavesh.metrowave.MetrowaveApp { *; }
-keep class com.kavesh.metrowave.MainActivity { *; }
-keep class com.kavesh.metrowave.viewmodel.MetrowaveViewModel { <init>(android.app.Application); }
-keep class com.kavesh.metrowave.playback.MetrowavePlaybackService { *; }
-keep class com.kavesh.metrowave.bridge.** { *; }
-keep,includedescriptorclasses class org.rustls.platformverifier.** { *; }
-keepattributes *Annotation*,Signature,InnerClasses,EnclosingMethod,Exceptions

-keep,includedescriptorclasses class com.kavesh.metrowave.model.** { *; }
-keepclassmembers class com.kavesh.metrowave.model.** {
    *** Companion;
    kotlinx.serialization.KSerializer serializer(...);
}
-keepclassmembers class kotlinx.serialization.json.** { *; }

-dontwarn org.conscrypt.**
-dontwarn org.bouncycastle.**
-dontwarn org.openjsse.**
