package com.kavesh.metrowave.bridge

import android.annotation.SuppressLint
import android.app.Activity
import android.content.Intent
import android.os.Bundle
import android.view.Gravity
import android.webkit.CookieManager
import android.webkit.WebResourceRequest
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.FrameLayout
import android.widget.ImageButton
import android.widget.LinearLayout
import android.widget.TextView
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat

class WebLoginActivity : Activity() {
    companion object {
        const val EXTRA_COOKIE_HEADER = "cookieHeader"
        const val EXTRA_VISITOR_DATA = "visitorData"
        const val EXTRA_DATA_SYNC_ID = "dataSyncId"
        const val EXTRA_AUTH_USER = "authUser"

        private const val LOGIN_URL =
            "https://accounts.google.com/ServiceLogin?service=youtube&continue=https%3A%2F%2Fmusic.youtube.com%2F"
        private const val ORIGIN_URL = "https://music.youtube.com/"
    }

    private var webView: WebView? = null
    private var completed = false

    @SuppressLint("SetJavaScriptEnabled")
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)

        val root = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundColor(0xFF0D1017.toInt())
        }
        ViewCompat.setOnApplyWindowInsetsListener(root) { v, insets ->
            val sys = insets.getInsets(WindowInsetsCompat.Type.systemBars())
            v.setPadding(sys.left, sys.top, sys.right, sys.bottom)
            insets
        }

        val topBar = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(24, 16, 24, 16)
            setBackgroundColor(0xFF131720.toInt())
        }
        val closeBtn = ImageButton(this).apply {
            setImageResource(android.R.drawable.ic_menu_close_clear_cancel)
            setBackgroundColor(0)
            setColorFilter(0xFFE4E6EE.toInt())
            contentDescription = "Close"
            setOnClickListener {
                setResult(RESULT_CANCELED)
                finish()
            }
        }
        val title = TextView(this).apply {
            text = "Sign in to YouTube Music"
            textSize = 17f
            setTextColor(0xFFE4E6EE.toInt())
            setPadding(24, 0, 0, 0)
        }
        topBar.addView(closeBtn)
        topBar.addView(title)
        root.addView(topBar)

        val wv = WebView(this).apply {
            settings.javaScriptEnabled = true
            settings.domStorageEnabled = true
            webViewClient = object : WebViewClient() {
                override fun shouldOverrideUrlLoading(
                    view: WebView?,
                    request: WebResourceRequest?,
                ): Boolean = false

                override fun onPageFinished(view: WebView?, url: String?) {
                    checkLoginCookies(view, url.orEmpty())
                }
            }
        }
        webView = wv
        root.addView(
            wv,
            LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT,
                0,
                1f,
            ),
        )
        setContentView(root)
        wv.loadUrl(LOGIN_URL)
    }

    private fun checkLoginCookies(view: WebView?, currentUrl: String) {
        if (completed) return
        val cm = CookieManager.getInstance()
        val raw = cm.getCookie(ORIGIN_URL).orEmpty()
        val hasAuth = raw.contains("SAPISID=") || raw.contains("__Secure-3PAPISID=")
        if (!hasAuth || !currentUrl.startsWith("https://music.youtube.com")) return

        completed = true
        val js = "(function(){try{return JSON.stringify({" +
            "visitorData:(window.ytcfg&&ytcfg.get)?(ytcfg.get('VISITOR_DATA')||''):''," +
            "dataSyncId:(window.ytcfg&&ytcfg.get)?(ytcfg.get('DATASYNC_ID')||''):''," +
            "authUser:(window.ytcfg&&ytcfg.get)?String(ytcfg.get('SESSION_INDEX')||'0'):'0'" +
            "});}catch(e){return '{}';}})();"
        view?.evaluateJavascript(js) { jsonRaw ->
            val clean = jsonRaw?.trim()?.removePrefix("\"")?.removeSuffix("\"")
                ?.replace("\\\"", "\"")
                .orEmpty()
            val vd = Regex("\"visitorData\":\"([^\"]*)\"").find(clean)?.groupValues?.getOrNull(1).orEmpty()
            val dsid = Regex("\"dataSyncId\":\"([^\"]*)\"").find(clean)?.groupValues?.getOrNull(1).orEmpty()
            val au = Regex("\"authUser\":\"([^\"]*)\"").find(clean)?.groupValues?.getOrNull(1).orEmpty()
                .ifBlank { "0" }
            setResult(
                RESULT_OK,
                Intent().apply {
                    putExtra(EXTRA_COOKIE_HEADER, raw)
                    putExtra(EXTRA_VISITOR_DATA, vd)
                    putExtra(EXTRA_DATA_SYNC_ID, dsid)
                    putExtra(EXTRA_AUTH_USER, au)
                },
            )
            finish()
        }
    }

    override fun onDestroy() {
        webView?.destroy()
        webView = null
        super.onDestroy()
    }
}
