package com.kavesh.metrowave.bridge

import android.annotation.SuppressLint
import android.content.Context
import android.os.Handler
import android.os.Looper
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.annotation.Keep
import com.kavesh.metrowave.model.JniEnvelope
import com.kavesh.metrowave.model.MetroJson
import kotlinx.serialization.KSerializer
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.builtins.nullable
import kotlinx.serialization.builtins.serializer
import kotlinx.serialization.serializer
import java.io.ByteArrayInputStream
import java.util.concurrent.CompletableFuture
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean

@Suppress("DEPRECATION")
@Keep
class MetrowaveBridge(private val appContext: Context) {
    private val mainHandler = Handler(Looper.getMainLooper())
    @Volatile
    private var webView: WebView? = null
    @Volatile
    private var loadedOrigin: String? = null
    @Volatile
    private var pageReady = false

    /** Invoked synchronously by Rust BotGuard WebPO provider off the main thread. */
    @Keep
    @SuppressLint("SetJavaScriptEnabled")
    fun evaluateBotGuard(
        originUrl: String,
        userAgent: String,
        initScript: String,
        script: String,
    ): String {
        if (Looper.myLooper() == Looper.getMainLooper()) {
            return "__BOTGUARD_ERR__:Cannot evaluate BotGuard on main thread"
        }
        val future = CompletableFuture<String>()
        mainHandler.post {
            try {
                ensureWebView(originUrl, userAgent, initScript) { wv ->
                    wv.evaluateJavascript(script) { value ->
                        future.complete(value ?: "null")
                    }
                }
            } catch (t: Throwable) {
                future.complete("__BOTGUARD_ERR__:${t.message ?: t.javaClass.simpleName}")
            }
        }
        return try {
            future.get(15, TimeUnit.SECONDS)
        } catch (t: Throwable) {
            "__BOTGUARD_ERR__:${t.message ?: "BotGuard timeout"}"
        }
    }

    @SuppressLint("SetJavaScriptEnabled")
    private fun ensureWebView(
        originUrl: String,
        userAgent: String,
        initScript: String,
        onReady: (WebView) -> Unit,
    ) {
        val existing = webView
        if (existing != null && pageReady && loadedOrigin == originUrl) {
            onReady(existing)
            return
        }
        val wv = existing ?: WebView(appContext).apply {
            settings.javaScriptEnabled = true
            settings.domStorageEnabled = true
            settings.cacheMode = WebSettings.LOAD_DEFAULT
            settings.userAgentString = userAgent
            webView = this
        }
        loadedOrigin = originUrl
        pageReady = false
        wv.webViewClient = object : WebViewClient() {
            override fun shouldInterceptRequest(
                view: WebView?,
                request: WebResourceRequest?,
            ): WebResourceResponse? {
                val u = request?.url?.toString().orEmpty()
                if (u == originUrl) {
                    val html = "<!doctype html><html><head><script>$initScript</script></head><body></body></html>"
                    return WebResourceResponse("text/html", "utf-8", ByteArrayInputStream(html.toByteArray()))
                }
                return super.shouldInterceptRequest(view, request)
            }

            override fun onPageFinished(view: WebView?, url: String?) {
                pageReady = true
                wv.evaluateJavascript(initScript) {
                    onReady(wv)
                }
            }
        }
        wv.loadUrl(originUrl)
    }

    fun destroy() {
        mainHandler.post {
            webView?.destroy()
            webView = null
            pageReady = false
        }
    }
}

@Keep
object NativeEngine {
    private val loaded = AtomicBoolean(false)

    fun ensureLoaded() {
        if (loaded.compareAndSet(false, true)) {
            System.loadLibrary("metrowave_jni")
        }
    }

    external fun nativeInit(
        context: Context,
        filesDir: String,
        cacheDir: String,
        bridgeObj: Any,
    ): String

    external fun nativeSetThemeHints(
        accentArgb: Long,
        darkMode: Boolean,
        artworkSeed: Long,
    ): String

    external fun nativeLoadHome(continuation: String?, params: String?): String
    external fun nativeLoadExplore(): String
    external fun nativeLoadCharts(): String
    external fun nativeBrowse(browseId: String?, params: String?, continuation: String?): String
    external fun nativeLoadAlbum(albumId: String): String
    external fun nativeLoadArtist(artistId: String): String
    external fun nativeLoadPlaylist(playlistId: String): String

    external fun nativeSearchSummary(query: String): String
    external fun nativeSearchFiltered(query: String?, filter: String?, continuation: String?): String
    external fun nativeSearchSuggestions(query: String): String
    external fun nativeDeleteSearchHistory(query: String): String

    external fun nativeResolveStream(songJson: String, wantVideo: Boolean): String
    external fun nativeFetchLyrics(songJson: String, forceRefresh: Boolean): String
    external fun nativeTranslateLyrics(songId: String, linesJson: String): String

    external fun nativeGetLibraryData(): String
    external fun nativeToggleLike(songJson: String): String
    external fun nativeToggleLibrary(songJson: String): String
    external fun nativePlaylistAction(action: String, playlistId: String, arg: String): String
    external fun nativeDownloadSong(songJson: String): String
    external fun nativeDeleteDownload(songId: String): String
    external fun nativeRecordPlay(songJson: String, playedMs: Long): String

    external fun nativeQueueAction(actionJson: String): String
    external fun nativeSleepTimer(action: String, minutes: Long): String
    external fun nativeGetPalette(artworkUrl: String?): String
    external fun nativeGetEqCatalog(): String
    external fun nativeFetchAutoEqIndex(): String
    external fun nativeFetchAutoEqProfile(entryJson: String): String
    external fun nativeRecognizePcm16(samples: ShortArray, sampleRate: Int): String
    external fun nativeGetSponsorBlock(songJson: String): String

    external fun nativeUpdateSetting(key: String, kind: String, value: String): String
    external fun nativeSyncCookies(
        cookieHeader: String,
        visitorData: String,
        dataSyncId: String,
        authUser: String,
    ): String

    external fun nativeMaintenance(action: String, pathArg: String): String
    external fun nativeListenTogether(reqJson: String): String
    external fun nativeShutdown()

    inline fun <reified T> unwrap(rawJson: String): Result<T> {
        return try {
            val env = MetroJson.decodeFromString(
                JniEnvelope.serializer(serializer<T>()),
                rawJson,
            )
            if (env.ok && env.data != null) {
                Result.success(env.data)
            } else {
                Result.failure(IllegalStateException(env.error ?: "Unknown Rust error"))
            }
        } catch (t: Throwable) {
            Result.failure(t)
        }
    }

    inline fun <reified T : Any> unwrapNullable(rawJson: String): Result<T?> {
        return try {
            val env = MetroJson.decodeFromString(
                JniEnvelope.serializer(serializer<T>().nullable),
                rawJson,
            )
            if (env.ok) Result.success(env.data)
            else Result.failure(IllegalStateException(env.error ?: "Unknown Rust error"))
        } catch (t: Throwable) {
            Result.failure(t)
        }
    }

    fun <T> unwrapList(rawJson: String, itemSerializer: KSerializer<T>): Result<List<T>> {
        return try {
            val env = MetroJson.decodeFromString(
                JniEnvelope.serializer(ListSerializer(itemSerializer)),
                rawJson,
            )
            if (env.ok && env.data != null) {
                Result.success(env.data)
            } else {
                Result.failure(IllegalStateException(env.error ?: "Unknown Rust error"))
            }
        } catch (t: Throwable) {
            Result.failure(t)
        }
    }

    fun unwrapUnit(rawJson: String): Result<Unit> {
        return try {
            val env = MetroJson.decodeFromString(
                JniEnvelope.serializer(Boolean.serializer()),
                rawJson,
            )
            if (env.ok) Result.success(Unit)
            else Result.failure(IllegalStateException(env.error ?: "Operation failed"))
        } catch (t: Throwable) {
            Result.failure(t)
        }
    }
}
