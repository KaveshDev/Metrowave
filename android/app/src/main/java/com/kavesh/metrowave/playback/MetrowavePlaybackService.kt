package com.kavesh.metrowave.playback

import android.app.PendingIntent
import android.content.Intent
import android.media.audiofx.DynamicsProcessing
import android.media.audiofx.Equalizer
import android.net.Uri
import android.os.Build
import android.os.Bundle
import androidx.annotation.OptIn
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.MediaMetadata
import androidx.media3.common.PlaybackParameters
import androidx.media3.common.Player
import androidx.media3.common.TrackSelectionParameters
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.DefaultDataSource
import androidx.media3.datasource.DefaultHttpDataSource
import androidx.media3.exoplayer.DefaultLoadControl
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import androidx.media3.session.MediaSession
import androidx.media3.session.MediaSessionService
import com.kavesh.metrowave.MainActivity
import com.kavesh.metrowave.model.EqualizerProfileDto
import com.kavesh.metrowave.model.SongItem
import com.kavesh.metrowave.model.StreamSourceDto
import kotlin.math.roundToInt

class MetrowavePlaybackService : MediaSessionService() {
    companion object {
        @Volatile
        var instance: MetrowavePlaybackService? = null
            private set

        @Volatile
        var onTrackCompletedCallback: (() -> Unit)? = null

        @Volatile
        var onSessionSkipNext: (() -> Unit)? = null

        @Volatile
        var onSessionSkipPrevious: (() -> Unit)? = null
    }

    private var player: ExoPlayer? = null
    private var mediaSession: MediaSession? = null
    private var httpFactory: DefaultHttpDataSource.Factory? = null
    private var dynamicsProcessing: DynamicsProcessing? = null
    private var legacyEq: Equalizer? = null

    private var eqEnabled = false
    private var eqProfile: EqualizerProfileDto? = null
    private var audioBoostDb = 0f
    private var normGainLinear = 1.0f

    @OptIn(UnstableApi::class)
    override fun onCreate() {
        super.onCreate()
        instance = this

        val http = DefaultHttpDataSource.Factory()
            .setAllowCrossProtocolRedirects(true)
            .setConnectTimeoutMs(12_000)
            .setReadTimeoutMs(20_000)
        httpFactory = http

        // Conservative ExoPlayer buffer limits minimize RAM while remaining stutter-free.
        val loadControl = DefaultLoadControl.Builder()
            .setBufferDurationsMs(10_000, 30_000, 1_500, 3_000)
            .setTargetBufferBytes(8 * 1024 * 1024)
            .setPrioritizeTimeOverSizeThresholds(true)
            .build()

        val exo = ExoPlayer.Builder(this)
            .setMediaSourceFactory(DefaultMediaSourceFactory(DefaultDataSource.Factory(this, http)))
            .setLoadControl(loadControl)
            .setAudioAttributes(
                AudioAttributes.Builder()
                    .setContentType(C.AUDIO_CONTENT_TYPE_MUSIC)
                    .setUsage(C.USAGE_MEDIA)
                    .build(),
                true,
            )
            .setHandleAudioBecomingNoisy(true)
            .setWakeMode(C.WAKE_MODE_NETWORK)
            .build()

        // Prefer hardware audio offload for minimum screen-off CPU wakeups and battery drain.
        exo.trackSelectionParameters = exo.trackSelectionParameters
            .buildUpon()
            .setAudioOffloadPreferences(
                TrackSelectionParameters.AudioOffloadPreferences.Builder()
                    .setAudioOffloadMode(
                        TrackSelectionParameters.AudioOffloadPreferences.AUDIO_OFFLOAD_MODE_ENABLED,
                    )
                    .build(),
            )
            .build()

        exo.addListener(object : Player.Listener {
            override fun onPlaybackStateChanged(playbackState: Int) {
                if (playbackState == Player.STATE_ENDED) {
                    onTrackCompletedCallback?.invoke()
                }
            }

            override fun onAudioSessionIdChanged(audioSessionId: Int) {
                attachEqualizerSession(audioSessionId)
            }
        })
        player = exo

        val launchPi = PendingIntent.getActivity(
            this,
            0,
            Intent(this, MainActivity::class.java),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )

        mediaSession = MediaSession.Builder(this, exo)
            .setSessionActivity(launchPi)
            .setCallback(object : MediaSession.Callback {
                override fun onPostConnect(
                    session: MediaSession,
                    controller: MediaSession.ControllerInfo,
                ) {
                    super.onPostConnect(session, controller)
                }
            })
            .build()
    }

    override fun onGetSession(controllerInfo: MediaSession.ControllerInfo): MediaSession? {
        return mediaSession
    }

    @OptIn(UnstableApi::class)
    fun playResolvedSource(
        song: SongItem,
        source: StreamSourceDto,
        autoplay: Boolean,
    ) {
        val exo = player ?: return
        val hdrMap = mutableMapOf<String, String>()
        for (pair in source.headers) {
            if (pair.size >= 2) {
                hdrMap[pair[0]] = pair[1]
            }
        }
        httpFactory?.setDefaultRequestProperties(hdrMap)

        val meta = MediaMetadata.Builder()
            .setTitle(song.displayTitle())
            .setArtist(song.displayArtists())
            .setAlbumTitle(song.album?.name)
            .setArtworkUri(song.thumbnail?.let(Uri::parse))
            .build()

        val mediaItem = MediaItem.Builder()
            .setMediaId(song.id)
            .setUri(Uri.parse(source.uri))
            .setMediaMetadata(meta)
            .apply {
                if (source.isHls) {
                    setMimeType("application/x-mpegURL")
                }
            }
            .build()

        normGainLinear = source.targetGainLinear.coerceIn(0.15f, 1.5f)
        exo.volume = normGainLinear
        exo.setMediaItem(mediaItem)
        exo.prepare()
        exo.playWhenReady = autoplay
    }

    fun getExoPlayer(): ExoPlayer? = player

    fun setTempo(speed: Float, pitch: Float) {
        player?.playbackParameters = PlaybackParameters(
            speed.coerceIn(0.25f, 3.0f),
            pitch.coerceIn(0.5f, 2.0f),
        )
    }

    fun applyEqAndBoost(enabled: Boolean, profile: EqualizerProfileDto?, boostDb: Float) {
        eqEnabled = enabled
        eqProfile = profile
        audioBoostDb = boostDb.coerceIn(0f, 12f)
        player?.let { attachEqualizerSession(it.audioSessionId) }
    }

    private fun attachEqualizerSession(audioSessionId: Int) {
        if (audioSessionId == C.AUDIO_SESSION_ID_UNSET || audioSessionId == 0) return
        val shouldEnable = eqEnabled || audioBoostDb > 0.1f

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            runCatching {
                legacyEq?.release()
                legacyEq = null
                dynamicsProcessing?.release()
                dynamicsProcessing = null
                if (!shouldEnable) return@runCatching

                val bands = eqProfile?.bands.orEmpty()
                val bandCount = bands.size.coerceIn(1, 16)
                val cfg = DynamicsProcessing.Config.Builder(
                    DynamicsProcessing.VARIANT_FAVOR_FREQUENCY_RESOLUTION,
                    1,
                    false,
                    0,
                    eqEnabled && bands.isNotEmpty(),
                    bandCount,
                    false,
                    0,
                    audioBoostDb > 0.1f,
                ).build()
                val dp = DynamicsProcessing(0, audioSessionId, cfg)
                dp.setInputGainAllChannelsTo((eqProfile?.preamp?.toFloat() ?: 0f) + audioBoostDb)
                if (eqEnabled && bands.isNotEmpty()) {
                    bands.take(bandCount).forEachIndexed { idx, b ->
                        val eqBand = DynamicsProcessing.EqBand(true, b.frequency.toFloat(), b.gain.toFloat())
                        dp.setPostEqBandAllChannelsTo(idx, eqBand)
                    }
                }
                dp.enabled = true
                dynamicsProcessing = dp
            }
        } else {
            runCatching {
                legacyEq?.release()
                legacyEq = null
                if (!shouldEnable) return@runCatching
                val eq = Equalizer(0, audioSessionId)
                val range = eq.bandLevelRange
                val numBands = eq.numberOfBands.toInt()
                val profileBands = eqProfile?.bands.orEmpty()
                for (i in 0 until numBands) {
                    val centerHz = eq.getCenterFreq(i.toShort()) / 1000.0
                    val nearest = profileBands.minByOrNull { kotlin.math.abs(it.frequency - centerHz) }
                    val mb = ((nearest?.gain ?: 0.0) * 100.0).roundToInt()
                        .coerceIn(range[0].toInt(), range[1].toInt())
                    eq.setBandLevel(i.toShort(), mb.toShort())
                }
                eq.enabled = true
                legacyEq = eq
            }
        }
    }

    override fun onTaskRemoved(rootIntent: Intent?) {
        val p = player
        if (p == null || !p.playWhenReady || p.mediaItemCount == 0) {
            stopSelf()
        }
    }

    override fun onDestroy() {
        dynamicsProcessing?.release()
        legacyEq?.release()
        mediaSession?.release()
        player?.release()
        mediaSession = null
        player = null
        instance = null
        super.onDestroy()
    }
}
