use std::sync::Arc;

use metrolist_db::{MusicDatabase, dao_song::search_library_songs};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::client::InnerTubeClient;
use crate::error::Result;
use crate::extractor::StreamResolver;
use crate::models::{
    AccountInfo, AlbumItem, AudioQuality, BrowsePageData, ContentHints, ExtractedStream,
    HomePageData, MUSIC_VIDEO_TYPE_UNSPECIFIED_VIDEO, PlaylistItem, SearchFilter,
    SearchSummaryPage, SongItem, YTItem, YouTubeClient, YouTubeHistoryEntry,
};
use crate::parsers::{
    parse_account_menu, parse_album_page, parse_artist_header_counts, parse_browse_page,
    parse_history_response, parse_home_page, parse_next_panel_songs, parse_playlist_page,
    parse_search_suggestions, parse_search_summary,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReturnYouTubeDislikeVotes {
    pub likes: i64,
    pub dislikes: i64,
    pub rating: Option<f64>,
    pub view_count: Option<i64>,
}

/// High-level YouTube Music repository bridging InnerTube, SQLite offline fallback, and stream extraction.
pub struct YouTubeRepository {
    client: InnerTubeClient,
    resolver: StreamResolver,
    db: Option<Arc<MusicDatabase>>,
}

impl YouTubeRepository {
    pub fn new(
        client: InnerTubeClient,
        resolver: StreamResolver,
        db: Option<Arc<MusicDatabase>>,
    ) -> Self {
        Self {
            client,
            resolver,
            db,
        }
    }

    pub fn inner_tube(&self) -> &InnerTubeClient {
        &self.client
    }

    pub fn stream_resolver(&self) -> &StreamResolver {
        &self.resolver
    }

    pub async fn home(
        &self,
        continuation: Option<&str>,
        params: Option<&str>,
    ) -> Result<HomePageData> {
        let login = self.client.session_snapshot().use_login_for_browse;
        let resp = self
            .client
            .browse(
                &YouTubeClient::WEB_REMIX,
                continuation.is_none().then_some("FEmusic_home"),
                params,
                continuation,
                login,
            )
            .await?;
        Ok(parse_home_page(&resp))
    }

    pub async fn explore(&self) -> Result<BrowsePageData> {
        let login = self.client.session_snapshot().use_login_for_browse;
        let resp = self
            .client
            .browse(
                &YouTubeClient::WEB_REMIX,
                Some("FEmusic_explore"),
                None,
                None,
                login,
            )
            .await?;
        Ok(parse_browse_page(&resp))
    }

    pub async fn charts(&self) -> Result<BrowsePageData> {
        let resp = self
            .client
            .browse(
                &YouTubeClient::WEB_REMIX,
                Some("FEmusic_charts"),
                None,
                None,
                false,
            )
            .await?;
        Ok(parse_browse_page(&resp))
    }

    pub async fn album(&self, album_id: &str) -> Result<(Option<AlbumItem>, Vec<SongItem>)> {
        let login = self.client.session_snapshot().use_login_for_browse;
        let resp = self
            .client
            .browse(&YouTubeClient::WEB_REMIX, Some(album_id), None, None, login)
            .await?;
        Ok(parse_album_page(&resp, album_id))
    }

    pub async fn artist(
        &self,
        channel_id: &str,
    ) -> Result<(Option<String>, Option<String>, BrowsePageData)> {
        let login = self.client.session_snapshot().use_login_for_browse;
        let resp = self
            .client
            .browse(
                &YouTubeClient::WEB_REMIX,
                Some(channel_id),
                None,
                None,
                login,
            )
            .await?;
        let (subs, listeners) = parse_artist_header_counts(&resp);
        let browse = parse_browse_page(&resp);
        Ok((subs, listeners, browse))
    }

    pub async fn playlist(
        &self,
        playlist_id: &str,
    ) -> Result<(Option<PlaylistItem>, BrowsePageData)> {
        let login = self.client.session_snapshot().use_login_for_browse;
        let norm_id = if playlist_id.starts_with("VL")
            || playlist_id.starts_with("PL")
            || playlist_id.starts_with("RD")
            || playlist_id == "LM"
        {
            if playlist_id.starts_with("VL") {
                playlist_id.to_string()
            } else {
                format!("VL{playlist_id}")
            }
        } else {
            playlist_id.to_string()
        };
        let resp = self
            .client
            .browse(&YouTubeClient::WEB_REMIX, Some(&norm_id), None, None, login)
            .await?;
        Ok(parse_playlist_page(&resp, playlist_id))
    }

    pub async fn browse(&self, browse_id: &str, params: Option<&str>) -> Result<BrowsePageData> {
        let session = self.client.session_snapshot();
        let set_login = browse_id.starts_with("FEmusic_library")
            || browse_id.starts_with("FEmusic_moods_and_genres")
            || browse_id == "VLSE"
            || browse_id == "VLRDPN"
            || session.use_login_for_browse;
        let resp = self
            .client
            .browse(
                &YouTubeClient::WEB_REMIX,
                Some(browse_id),
                params,
                None,
                set_login,
            )
            .await?;
        let mut page = parse_browse_page(&resp);
        if browse_id == "FEmusic_new_releases_videos" {
            for sec in &mut page.sections {
                for it in &mut sec.items {
                    if let YTItem::Song(s) = it
                        && s.music_video_type.is_none()
                    {
                        s.music_video_type = Some(MUSIC_VIDEO_TYPE_UNSPECIFIED_VIDEO.to_string());
                    }
                }
            }
        }
        Ok(page)
    }

    pub async fn browse_continuation(&self, token: &str) -> Result<BrowsePageData> {
        let login = self.client.session_snapshot().use_login_for_browse;
        let resp = self
            .client
            .browse(&YouTubeClient::WEB_REMIX, None, None, Some(token), login)
            .await?;
        Ok(parse_browse_page(&resp))
    }

    pub async fn search_summary(&self, query: &str) -> Result<SearchSummaryPage> {
        match self
            .client
            .search(&YouTubeClient::WEB_REMIX, Some(query), None, None)
            .await
        {
            Ok(resp) => Ok(parse_search_summary(&resp)),
            Err(_) => {
                // Offline library fallback when network is unavailable.
                if let Some(db) = &self.db {
                    let offline =
                        db.with_conn(|conn| search_library_songs(conn, query, 25, 0, false))?;
                    if !offline.is_empty() {
                        let items = offline
                            .into_iter()
                            .map(|s| {
                                YTItem::Song(SongItem {
                                    id: s.song.id,
                                    title: s.song.title,
                                    custom_title: s.song.custom_title,
                                    custom_artist: s.song.custom_artist,
                                    thumbnail: s.song.thumbnail_url,
                                    artists: Vec::new(),
                                    album: None,
                                    duration: (s.song.duration > 0)
                                        .then_some(s.song.duration as i64),
                                    is_explicit: s.song.explicit,
                                    playlist_set_video_id: None,
                                    endpoint_params: None,
                                    library_add_token: None,
                                    library_remove_token: None,
                                    music_video_type: None,
                                    explicitness: s.song.explicitness,
                                    is_unavailable: false,
                                    is_uploaded: s.song.is_uploaded,
                                    is_local: s.song.is_local,
                                    year: s.song.year,
                                    upload_entity_id: s.song.upload_entity_id,
                                    play_count_text: None,
                                    is_new: false,
                                    podcast_id: None,
                                })
                            })
                            .collect();
                        return Ok(SearchSummaryPage {
                            summaries: vec![crate::models::SearchSummary {
                                title: "Library".into(),
                                items,
                                is_top_result: false,
                            }],
                            online_search_failed: true,
                        });
                    }
                }
                Ok(SearchSummaryPage {
                    summaries: Vec::new(),
                    online_search_failed: true,
                })
            }
        }
    }

    pub async fn search_filtered(
        &self,
        query: &str,
        filter: SearchFilter,
    ) -> Result<BrowsePageData> {
        let resp = self
            .client
            .search(
                &YouTubeClient::WEB_REMIX,
                Some(query),
                Some(filter.params()),
                None,
            )
            .await?;
        let mut page = parse_browse_page(&resp);
        if filter == SearchFilter::Video {
            for sec in &mut page.sections {
                for it in &mut sec.items {
                    if let YTItem::Song(s) = it
                        && s.music_video_type.is_none()
                    {
                        s.music_video_type = Some(MUSIC_VIDEO_TYPE_UNSPECIFIED_VIDEO.to_string());
                    }
                }
            }
        }
        Ok(page)
    }

    pub async fn search_continuation(&self, token: &str) -> Result<BrowsePageData> {
        let resp = self
            .client
            .search(&YouTubeClient::WEB_REMIX, None, None, Some(token))
            .await?;
        Ok(parse_browse_page(&resp))
    }

    pub async fn search_suggestions(&self, input: &str) -> Result<(Vec<String>, Vec<YTItem>)> {
        let resp = self
            .client
            .get_search_suggestions(&YouTubeClient::WEB_REMIX, input)
            .await?;
        Ok(parse_search_suggestions(&resp))
    }

    pub async fn next_up(
        &self,
        video_id: Option<&str>,
        playlist_id: Option<&str>,
        params: Option<&str>,
        continuation: Option<&str>,
    ) -> Result<(Vec<SongItem>, Option<String>)> {
        let resp = self
            .client
            .next(
                &YouTubeClient::WEB_REMIX,
                video_id,
                playlist_id,
                None,
                None,
                params,
                continuation,
            )
            .await?;
        Ok(parse_next_panel_songs(&resp))
    }

    pub async fn history(
        &self,
        continuation: Option<&str>,
    ) -> Result<(Vec<YouTubeHistoryEntry>, Option<String>)> {
        let resp = self
            .client
            .browse(
                &YouTubeClient::WEB_REMIX,
                continuation.is_none().then_some("FEmusic_history"),
                None,
                continuation,
                true,
            )
            .await?;
        Ok(parse_history_response(&resp))
    }

    pub async fn account_info(&self) -> Result<Option<AccountInfo>> {
        let resp = self.client.account_menu().await?;
        Ok(parse_account_menu(&resp))
    }

    pub async fn like_song(&self, video_id: &str, like: bool) -> Result<()> {
        let action = if like { "like" } else { "removelike" };
        let _ = self.client.like_video(video_id, action).await?;
        Ok(())
    }

    pub async fn add_to_playlist(&self, playlist_id: &str, video_id: &str) -> Result<()> {
        let _ = self
            .client
            .edit_playlist(
                playlist_id,
                json!([{ "action": "ACTION_ADD_VIDEO", "addedVideoId": video_id }]),
            )
            .await?;
        Ok(())
    }

    pub async fn remove_from_playlist(
        &self,
        playlist_id: &str,
        video_id: &str,
        set_video_id: &str,
    ) -> Result<()> {
        let _ = self
            .client
            .edit_playlist(
                playlist_id,
                json!([{
                    "action": "ACTION_REMOVE_VIDEO",
                    "removedVideoId": video_id,
                    "setVideoId": set_video_id
                }]),
            )
            .await?;
        Ok(())
    }

    pub async fn resolve_stream(
        &self,
        video_id: &str,
        hints: ContentHints,
        quality: AudioQuality,
        override_client_id: Option<&str>,
    ) -> Result<ExtractedStream> {
        self.resolver
            .resolve(video_id, hints, quality, override_client_id)
            .await
    }

    /// Queries ReturnYouTubeDislike API for community vote counts on music videos.
    pub async fn return_youtube_dislike_votes(
        &self,
        video_id: &str,
    ) -> Result<Option<ReturnYouTubeDislikeVotes>> {
        let resp = self
            .client
            .http()
            .get(format!(
                "https://returnyoutubedislikeapi.com/votes?videoId={video_id}"
            ))
            .send()
            .await?;
        if !resp.status().is_success() {
            return Ok(None);
        }
        Ok(resp.json().await.ok())
    }
}
