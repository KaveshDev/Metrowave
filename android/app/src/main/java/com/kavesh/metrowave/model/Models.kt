@file:OptIn(kotlinx.serialization.ExperimentalSerializationApi::class)

package com.kavesh.metrowave.model

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonClassDiscriminator

val MetroJson = Json {
    ignoreUnknownKeys = true
    isLenient = true
    coerceInputValues = true
    classDiscriminator = "kind"
}

@Serializable
data class JniEnvelope<T>(
    val ok: Boolean,
    val data: T? = null,
    val error: String? = null,
)

@Serializable
data class SchemeDto(
    val primary: Long = 0xff4285f4,
    val onPrimary: Long = 0xffffffff,
    val primaryContainer: Long = 0xff1e3a6e,
    val onPrimaryContainer: Long = 0xffd6e2ff,
    val inversePrimary: Long = 0xffadc6ff,
    val secondary: Long = 0xffbbc6e4,
    val onSecondary: Long = 0xff253048,
    val secondaryContainer: Long = 0xff3b4760,
    val onSecondaryContainer: Long = 0xffd7e2ff,
    val tertiary: Long = 0xffdfb8f6,
    val onTertiary: Long = 0xff402456,
    val tertiaryContainer: Long = 0xff583b6e,
    val onTertiaryContainer: Long = 0xfff5d9ff,
    val background: Long = 0xff0d1017,
    val onBackground: Long = 0xffe4e6ee,
    val surface: Long = 0xff0d1017,
    val onSurface: Long = 0xffe4e6ee,
    val surfaceVariant: Long = 0xff222834,
    val onSurfaceVariant: Long = 0xffb8c0d0,
    val surfaceContainerLowest: Long = 0xff080a0f,
    val surfaceContainerLow: Long = 0xff131720,
    val surfaceContainer: Long = 0xff181c26,
    val surfaceContainerHigh: Long = 0xff1f2531,
    val surfaceContainerHighest: Long = 0xff282f3e,
    val outline: Long = 0xff6e7789,
    val outlineVariant: Long = 0xff323949,
    val error: Long = 0xffffb4ab,
    val onError: Long = 0xff690005,
    val isDark: Boolean = true,
    val pureBlack: Boolean = false,
    val sourceColor: Long = 0xff4285f4,
)

@Serializable
data class ArtistTiny(
    val id: String? = null,
    val name: String = "",
    val thumbnail: String? = null,
)

@Serializable
data class AlbumTiny(
    val id: String? = null,
    val name: String = "",
)

@Serializable
data class SongItem(
    val id: String,
    val title: String,
    val customTitle: String? = null,
    val customArtist: String? = null,
    val thumbnail: String? = null,
    val artists: List<ArtistTiny> = emptyList(),
    val album: AlbumTiny? = null,
    val duration: Long? = null,
    val isExplicit: Boolean = false,
    val playlistSetVideoId: String? = null,
    val endpointParams: String? = null,
    val libraryAddToken: String? = null,
    val libraryRemoveToken: String? = null,
    val musicVideoType: String? = null,
    val explicitness: Boolean? = null,
    val isUnavailable: Boolean = false,
    val isUploaded: Boolean = false,
    val isLocal: Boolean = false,
    val year: Int? = null,
    val uploadEntityId: String? = null,
    val playCountText: String? = null,
    val isNew: Boolean = false,
    val podcastId: String? = null,
) {
    fun displayTitle(): String = customTitle?.takeIf { it.isNotBlank() } ?: title

    fun displayArtists(): String =
        customArtist?.takeIf { it.isNotBlank() }
            ?: artists.joinToString(", ") { it.name }.ifBlank { "Unknown Artist" }
}

@Serializable
data class AlbumItem(
    val id: String,
    val title: String,
    val thumbnail: String? = null,
    val artists: List<ArtistTiny> = emptyList(),
    val year: Int? = null,
    val isExplicit: Boolean = false,
    val playlistId: String? = null,
    val subtitle: String? = null,
) {
    fun displayArtists(): String = artists.joinToString(", ") { it.name }
}

@Serializable
data class ArtistItem(
    val id: String,
    val title: String,
    val thumbnail: String? = null,
    val subscribers: String? = null,
    val monthlyListeners: String? = null,
    val channelId: String? = null,
)

@Serializable
data class PlaylistItem(
    val id: String,
    val title: String,
    val thumbnail: String? = null,
    val author: String? = null,
    val authorId: String? = null,
    val songCount: String? = null,
)

@Serializable
data class PodcastItem(
    val id: String,
    val title: String,
    val thumbnail: String? = null,
    val author: String? = null,
    val channelId: String? = null,
)

@Serializable
data class EpisodeItem(
    val id: String,
    val title: String,
    val thumbnail: String? = null,
    val author: ArtistTiny? = null,
    val podcastId: String? = null,
    val duration: Long? = null,
    val subtitle: String? = null,
) {
    fun toSongItem(): SongItem = SongItem(
        id = id,
        title = title,
        thumbnail = thumbnail,
        artists = author?.let { listOf(it) } ?: emptyList(),
        duration = duration,
        podcastId = podcastId,
    )
}

@Serializable
data class BrowseItem(
    val id: String,
    val title: String,
    val params: String? = null,
    val thumbnail: String? = null,
)

@Serializable
@JsonClassDiscriminator("kind")
sealed class YTItem {
    @Serializable
    @SerialName("song")
    data class Song(
        val id: String,
        val title: String,
        val customTitle: String? = null,
        val customArtist: String? = null,
        val thumbnail: String? = null,
        val artists: List<ArtistTiny> = emptyList(),
        val album: AlbumTiny? = null,
        val duration: Long? = null,
        val isExplicit: Boolean = false,
        val musicVideoType: String? = null,
        val isUnavailable: Boolean = false,
        val isUploaded: Boolean = false,
        val isLocal: Boolean = false,
        val year: Int? = null,
        val playCountText: String? = null,
    ) : YTItem() {
        fun toSongItem(): SongItem = SongItem(
            id = id,
            title = title,
            customTitle = customTitle,
            customArtist = customArtist,
            thumbnail = thumbnail,
            artists = artists,
            album = album,
            duration = duration,
            isExplicit = isExplicit,
            musicVideoType = musicVideoType,
            isUnavailable = isUnavailable,
            isUploaded = isUploaded,
            isLocal = isLocal,
            year = year,
            playCountText = playCountText,
        )
    }

    @Serializable
    @SerialName("album")
    data class Album(
        val id: String,
        val title: String,
        val thumbnail: String? = null,
        val artists: List<ArtistTiny> = emptyList(),
        val year: Int? = null,
        val subtitle: String? = null,
    ) : YTItem()

    @Serializable
    @SerialName("artist")
    data class Artist(
        val id: String,
        val title: String,
        val thumbnail: String? = null,
        val subscribers: String? = null,
        val monthlyListeners: String? = null,
    ) : YTItem()

    @Serializable
    @SerialName("playlist")
    data class Playlist(
        val id: String,
        val title: String,
        val thumbnail: String? = null,
        val author: String? = null,
        val songCount: String? = null,
    ) : YTItem()

    @Serializable
    @SerialName("podcast")
    data class Podcast(
        val id: String,
        val title: String,
        val thumbnail: String? = null,
        val author: String? = null,
    ) : YTItem()

    @Serializable
    @SerialName("episode")
    data class Episode(
        val id: String,
        val title: String,
        val thumbnail: String? = null,
        val author: ArtistTiny? = null,
        val duration: Long? = null,
        val subtitle: String? = null,
    ) : YTItem()

    @Serializable
    @SerialName("browse")
    data class Browse(
        val id: String,
        val title: String,
        val params: String? = null,
        val thumbnail: String? = null,
    ) : YTItem()

    val itemId: String
        get() = when (this) {
            is Song -> id
            is Album -> id
            is Artist -> id
            is Playlist -> id
            is Podcast -> id
            is Episode -> id
            is Browse -> id
        }

    val itemTitle: String
        get() = when (this) {
            is Song -> customTitle ?: title
            is Album -> title
            is Artist -> title
            is Playlist -> title
            is Podcast -> title
            is Episode -> title
            is Browse -> title
        }

    val itemSubtitle: String
        get() = when (this) {
            is Song -> artists.joinToString(", ") { it.name }
            is Album -> subtitle ?: artists.joinToString(", ") { it.name }
            is Artist -> monthlyListeners ?: subscribers ?: "Artist"
            is Playlist -> author ?: songCount ?: "Playlist"
            is Podcast -> author ?: "Podcast"
            is Episode -> subtitle ?: author?.name ?: "Episode"
            is Browse -> "Browse"
        }

    val itemThumb: String?
        get() = when (this) {
            is Song -> thumbnail
            is Album -> thumbnail
            is Artist -> thumbnail
            is Playlist -> thumbnail
            is Podcast -> thumbnail
            is Episode -> thumbnail
            is Browse -> thumbnail
        }
}

@Serializable
data class Chip(
    val title: String,
    val params: String? = null,
    val browseId: String? = null,
)

@Serializable
data class HomeSection(
    val title: String,
    val browseId: String? = null,
    val params: String? = null,
    val items: List<YTItem> = emptyList(),
)

@Serializable
data class HomePageData(
    val chips: List<Chip> = emptyList(),
    val sections: List<HomeSection> = emptyList(),
    val continuation: String? = null,
)

@Serializable
data class BrowsePageData(
    val title: String? = null,
    val sections: List<HomeSection> = emptyList(),
    val continuation: String? = null,
)

@Serializable
data class AlbumPageData(
    val album: AlbumItem? = null,
    val songs: List<SongItem> = emptyList(),
)

@Serializable
data class ArtistPageData(
    val subscriberCount: String? = null,
    val monthlyListeners: String? = null,
    val page: BrowsePageData = BrowsePageData(),
)

@Serializable
data class PlaylistPageData(
    val playlist: PlaylistItem? = null,
    val page: BrowsePageData = BrowsePageData(),
)

@Serializable
data class SearchSummary(
    val title: String,
    val items: List<YTItem> = emptyList(),
    val isTopResult: Boolean = false,
)

@Serializable
data class SearchSummaryPage(
    val summaries: List<SearchSummary> = emptyList(),
    val onlineSearchFailed: Boolean = false,
)

@Serializable
data class SuggestionsDto(
    val queries: List<String> = emptyList(),
    val items: List<YTItem> = emptyList(),
    val history: List<String> = emptyList(),
)

@Serializable
data class StreamHeaderPair(
    val first: String = "",
    val second: String = "",
)

@Serializable
data class StreamSourceDto(
    val songId: String,
    val uri: String,
    val headers: List<List<String>> = emptyList(),
    val isLocalFile: Boolean = false,
    val isHls: Boolean = false,
    val mimeType: String? = null,
    val videoUrl: String? = null,
    val loudnessDb: Double? = null,
    val perceptualLoudnessDb: Double? = null,
    val targetGainLinear: Float = 1.0f,
    val durationMsHint: Long? = null,
)

@Serializable
data class QueueEntry(
    val key: Long,
    val song: SongItem,
    val sourceTitle: String? = null,
    val isRecommendation: Boolean = false,
)

@Serializable
data class QueueSnapshotDto(
    val entries: List<QueueEntry> = emptyList(),
    val currentIndex: Int = -1,
    val repeatMode: Int = 0,
    val isShuffled: Boolean = false,
    val locked: Boolean = false,
    val canNext: Boolean = false,
    val canPrevious: Boolean = false,
    val sourceTitle: String? = null,
)

@Serializable
data class DbSongDto(
    val item: SongItem,
    val liked: Boolean = false,
    val inLibrary: Boolean = false,
    val downloaded: Boolean = false,
    val cached: Boolean = false,
    val totalPlayTimeMs: Long = 0L,
)

@Serializable
data class PlaylistSummaryDto(
    val id: String,
    val name: String,
    val browseId: String? = null,
    val songCount: Int = 0,
    val thumbnails: List<String> = emptyList(),
    val isEditable: Boolean = true,
    val isLocal: Boolean = true,
)

@Serializable
data class ArtistSummaryDto(
    val id: String,
    val name: String,
    val thumbnailUrl: String? = null,
    val songCount: Int = 0,
)

@Serializable
data class AlbumSummaryDto(
    val id: String,
    val title: String,
    val thumbnailUrl: String? = null,
    val year: Int? = null,
    val artists: String = "",
    val songCount: Int = 0,
)

@Serializable
data class HistoryItemDto(
    val id: Long,
    val songId: String,
    val title: String,
    val artists: String,
    val album: String? = null,
    val duration: Long? = null,
    val thumbnailUrl: String? = null,
    val playedAt: Long,
    val song: SongItem,
)

@Serializable
data class StatGroupDto(
    val id: String,
    val title: String,
    val artists: String = "",
    val thumbnailUrl: String? = null,
    val playCount: Long = 0,
    val playTimeMs: Long = 0,
)

@Serializable
data class StatsPeriodDto(
    val playCount: Long = 0,
    val playTimeMs: Long = 0,
    val topSongs: List<StatGroupDto> = emptyList(),
    val topArtists: List<StatGroupDto> = emptyList(),
    val topAlbums: List<StatGroupDto> = emptyList(),
)

@Serializable
data class LibraryDataDto(
    val librarySongs: List<DbSongDto> = emptyList(),
    val likedSongs: List<DbSongDto> = emptyList(),
    val downloadedSongs: List<DbSongDto> = emptyList(),
    val playlists: List<PlaylistSummaryDto> = emptyList(),
    val artists: List<ArtistSummaryDto> = emptyList(),
    val albums: List<AlbumSummaryDto> = emptyList(),
    val history: List<HistoryItemDto> = emptyList(),
    val stats7d: StatsPeriodDto = StatsPeriodDto(),
    val stats30d: StatsPeriodDto = StatsPeriodDto(),
    val statsAll: StatsPeriodDto = StatsPeriodDto(),
)

@Serializable
data class LyricsWord(
    val text: String,
    val startTime: Double,
    val endTime: Double,
    val hasTrailingSpace: Boolean = false,
)

@Serializable
data class LyricsLine(
    val time: Long,
    val text: String,
    val words: List<LyricsWord>? = null,
    val romanizedText: String? = null,
    val translatedText: String? = null,
)

@Serializable
data class LyricsPayloadDto(
    val songId: String,
    val provider: String,
    val offsetMs: Int = 0,
    val timingKind: String = "LineSynced",
    val lines: List<LyricsLine> = emptyList(),
    val translatedLines: List<String> = emptyList(),
)

@Serializable
data class EqBandDto(
    val index: Int = 0,
    val frequency: Double = 100.0,
    val gain: Double = 0.0,
    val q: Double = 1.0,
)

@Serializable
data class EqualizerProfileDto(
    val id: String = "flat",
    val name: String = "Flat",
    val bands: List<EqBandDto> = emptyList(),
    val preamp: Double = 0.0,
)

@Serializable
data class EqCatalogDto(
    val presets: List<EqualizerProfileDto> = emptyList(),
    val activeEnabled: Boolean = false,
    val activeProfileJson: String = "",
)

@Serializable
data class AutoEqEntryDto(
    val name: String,
    val path: String,
    val source: String,
    val rig: String,
)

@Serializable
data class AutoEqIndexDto(
    val entries: List<AutoEqEntryDto> = emptyList(),
)

@Serializable
data class SleepTimerDto(
    val active: Boolean = false,
    val stopOnSongEnd: Boolean = false,
    val remainingSeconds: Long? = null,
)

@Serializable
data class RecognitionMatchDto(
    val trackId: String,
    val title: String,
    val artist: String,
    val album: String? = null,
    val coverArtUrl: String? = null,
    val youtubeVideoId: String? = null,
)

@Serializable
data class RecognitionDto(
    val matchFound: RecognitionMatchDto? = null,
)

@Serializable
data class SettingsSnapshotDto(
    val themeMode: Int = 1,
    val themePaletteStyle: Int = 0,
    val pureBlack: Boolean = false,
    val dynamicTheme: Boolean = true,
    val audioQuality: Int = 0,
    val audioNormalization: Boolean = true,
    val loudnessLevel: Int = 2,
    val skipSilence: Boolean = false,
    val crossfadeSeconds: Int = 0,
    val equalizerEnabled: Boolean = false,
    val equalizerProfileJson: String = "",
    val audioBoostDb: Float = 0f,
    val lyricsRomanize: Boolean = true,
    val lyricsTranslationLanguage: String = "en",
    val lyricsAiProvider: String = "Google Translate",
    val preferWordSyncedLyrics: Boolean = true,
    val sponsorBlockEnabled: Boolean = true,
    val hideRecentSearches: Boolean = false,
    val appLanguage: String = "SYSTEM",
    val contentCountry: String = "US",
    val contentLanguage: String = "en",
    val keepScreenOn: Int = 0,
    val audioCacheMaxMb: Int = 512,
    val songCacheEnabled: Boolean = true,
    val signedIn: Boolean = false,
    val accountName: String? = null,
    val accountEmail: String? = null,
    val accountChannelHandle: String? = null,
    val lastFmUsername: String = "",
    val listenbrainzTokenConfigured: Boolean = false,
    val listenTogetherServer: String = "wss://metroserverx.meowery.eu/ws",
)

@Serializable
data class AccountInfoDto(
    val name: String = "",
    val email: String? = null,
    val channelHandle: String? = null,
    val thumbnailUrl: String? = null,
)

@Serializable
data class InitPayloadDto(
    val scheme: SchemeDto,
    val settings: SettingsSnapshotDto,
    val queue: QueueSnapshotDto,
    val account: AccountInfoDto? = null,
    val recognitionSupported: Boolean = true,
)

@Serializable
data class LtUserDto(
    val userId: String,
    val username: String,
    val isHost: Boolean = false,
    val isConnected: Boolean = true,
)

@Serializable
data class LtRoomDto(
    val roomCode: String,
    val hostId: String,
    val users: List<LtUserDto> = emptyList(),
    val isPlaying: Boolean = false,
    val position: Long = 0,
    val queueTitle: String = "",
)

@Serializable
data class ListenTogetherSnapshotDto(
    val connected: Boolean = false,
    val room: LtRoomDto? = null,
    val events: List<String> = emptyList(),
)

@Serializable
data class LikeResultDto(
    val liked: Boolean,
)

@Serializable
data class LibraryToggleResultDto(
    val inLibrary: Boolean,
)
