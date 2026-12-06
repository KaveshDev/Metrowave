use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

pub const MUSIC_VIDEO_TYPE_ATV: &str = "MUSIC_VIDEO_TYPE_ATV";
pub const MUSIC_VIDEO_TYPE_OMV: &str = "MUSIC_VIDEO_TYPE_OMV";
pub const MUSIC_VIDEO_TYPE_UGC: &str = "MUSIC_VIDEO_TYPE_UGC";
pub const MUSIC_VIDEO_TYPE_UNSPECIFIED_VIDEO: &str = "MUSIC_VIDEO_TYPE_UNSPECIFIED_VIDEO";
pub const MUSIC_VIDEO_TYPE_PRIVATELY_OWNED_TRACK: &str = "MUSIC_VIDEO_TYPE_PRIVATELY_OWNED_TRACK";
pub const MUSIC_VIDEO_TYPE_PODCAST_EPISODE: &str = "MUSIC_VIDEO_TYPE_PODCAST_EPISODE";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct YouTubeLocale {
    pub gl: Option<String>,
    pub hl: Option<String>,
}

impl YouTubeLocale {
    /// Resolves `"SYSTEM"` gl/hl settings using the OS locale without hardcoded fallback defaults.
    pub fn resolve(configured_country: &str, configured_language: &str) -> Self {
        let sys_tag = sys_locale::get_locale();
        let (sys_lang, sys_region) = sys_tag
            .as_deref()
            .map(split_bcp47_tag)
            .unwrap_or((None, None));

        let gl = match configured_country.trim() {
            "" | "SYSTEM" => sys_region,
            explicit => Some(explicit.to_ascii_uppercase()),
        }
        .filter(|s| !s.is_empty());

        let hl = match configured_language.trim() {
            "" | "SYSTEM" => sys_lang,
            explicit => Some(explicit.replace('_', "-")),
        }
        .filter(|s| !s.is_empty());

        Self { gl, hl }
    }

    pub fn accept_language_header(&self) -> String {
        match (&self.hl, &self.gl) {
            (Some(hl), Some(gl)) => format!("{hl}-{gl},{hl};q=0.9"),
            (Some(hl), None) => hl.clone(),
            _ => "*".to_string(),
        }
    }
}

fn split_bcp47_tag(tag: &str) -> (Option<String>, Option<String>) {
    let base = tag.split(['.', '@']).next().unwrap_or("");
    let parts: Vec<&str> = base.split(['-', '_']).filter(|s| !s.is_empty()).collect();
    let raw_lang = parts.first().map(|s| s.to_ascii_lowercase());
    let lang = raw_lang.filter(|l| {
        !matches!(l.as_str(), "c" | "posix" | "und")
            && (2..=3).contains(&l.len())
            && l.chars().all(|c| c.is_ascii_alphabetic())
    });
    let region = parts
        .iter()
        .skip(1)
        .find(|p| p.len() == 2 && p.chars().all(|c| c.is_ascii_alphabetic()))
        .map(|s| s.to_ascii_uppercase());
    if lang.is_none() && region.is_none() {
        return (Some("en".to_string()), Some("US".to_string()));
    }
    (lang, region)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum PoTokenBinding {
    VisitorData,
    VideoId,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AudioQuality {
    Auto,
    Low,
    High,
    Mp4,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YouTubeClient {
    pub id: &'static str,
    pub client_name: &'static str,
    pub client_version: &'static str,
    pub client_id: &'static str,
    pub user_agent: &'static str,
    pub os_name: Option<&'static str>,
    pub os_version: Option<&'static str>,
    pub device_make: Option<&'static str>,
    pub device_model: Option<&'static str>,
    pub android_sdk_version: Option<&'static str>,
    pub platform: Option<&'static str>,
    pub friendly_name: &'static str,
    pub login_supported: bool,
    pub login_required: bool,
    pub use_signature_timestamp: bool,
    pub use_web_po_tokens: bool,
    pub require_po_token: bool,
    pub po_token_binding: Option<PoTokenBinding>,
    pub use_sabr: bool,
    pub is_embedded: bool,
    pub include_user_agent_in_context: bool,
    pub use_music_player_endpoint: bool,
    pub client_proto_id: i32,
}

impl YouTubeClient {
    const fn base(
        id: &'static str,
        client_name: &'static str,
        client_version: &'static str,
        client_id: &'static str,
        user_agent: &'static str,
        friendly_name: &'static str,
        client_proto_id: i32,
    ) -> Self {
        Self {
            id,
            client_name,
            client_version,
            client_id,
            user_agent,
            os_name: None,
            os_version: None,
            device_make: None,
            device_model: None,
            android_sdk_version: None,
            platform: None,
            friendly_name,
            login_supported: false,
            login_required: false,
            use_signature_timestamp: false,
            use_web_po_tokens: false,
            require_po_token: false,
            po_token_binding: None,
            use_sabr: false,
            is_embedded: false,
            include_user_agent_in_context: false,
            use_music_player_endpoint: false,
            client_proto_id,
        }
    }

    pub const USER_AGENT_WEB: &str =
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:140.0) Gecko/20100101 Firefox/140.0";

    pub const WEB_REMIX: Self = Self {
        login_supported: true,
        use_signature_timestamp: true,
        use_web_po_tokens: true,
        use_music_player_endpoint: true,
        ..Self::base(
            "WEB_REMIX",
            "WEB_REMIX",
            "1.20260708.01.00",
            "67",
            Self::USER_AGENT_WEB,
            "YouTube Music Web",
            67,
        )
    };

    pub const WEB_REMIX_SABR: Self = Self {
        id: "WEB_REMIX_SABR",
        use_sabr: true,
        po_token_binding: Some(PoTokenBinding::VisitorData),
        friendly_name: "Web Remix SABR",
        ..Self::WEB_REMIX
    };

    pub const WEB: Self = Self {
        login_supported: true,
        use_signature_timestamp: true,
        use_web_po_tokens: true,
        ..Self::base(
            "WEB",
            "WEB",
            "2.20260708.00.00",
            "1",
            Self::USER_AGENT_WEB,
            "YouTube Web",
            1,
        )
    };

    pub const WEB_SAFARI: Self = Self {
        friendly_name: "Web Safari",
        user_agent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/15.5 Safari/605.1.15,gzip(gfe)",
        ..Self::WEB
    };

    pub const WEB_SABR: Self = Self {
        id: "WEB_SABR",
        friendly_name: "Web SABR",
        po_token_binding: Some(PoTokenBinding::VideoId),
        use_sabr: true,
        ..Self::WEB
    };

    pub const MWEB_SABR: Self = Self {
        id: "MWEB_SABR",
        friendly_name: "Mobile Web SABR",
        po_token_binding: Some(PoTokenBinding::VideoId),
        use_sabr: true,
        ..Self::MWEB
    };

    pub const WEB_EMBEDDED_PLAYER: Self = Self {
        login_supported: true,
        use_signature_timestamp: true,
        is_embedded: true,
        ..Self::base(
            "WEB_EMBEDDED_PLAYER",
            "WEB_EMBEDDED_PLAYER",
            "2.20260708.00.00",
            "56",
            Self::USER_AGENT_WEB,
            "Web Embedded",
            56,
        )
    };

    pub const MWEB: Self = Self {
        login_supported: true,
        use_signature_timestamp: true,
        use_web_po_tokens: true,
        include_user_agent_in_context: true,
        ..Self::base(
            "MWEB",
            "MWEB",
            "2.20260708.05.00",
            "2",
            "Mozilla/5.0 (iPad; CPU OS 16_7_10 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/16.6 Mobile/15E148 Safari/604.1,gzip(gfe)",
            "Mobile Web",
            2,
        )
    };

    pub const ANDROID_VR_1_65: Self = Self {
        os_name: Some("Android"),
        os_version: Some("12L"),
        device_make: Some("Oculus"),
        device_model: Some("Quest 3"),
        android_sdk_version: Some("32"),
        include_user_agent_in_context: true,
        use_music_player_endpoint: true,
        ..Self::base(
            "ANDROID_VR_1_65",
            "ANDROID_VR",
            "1.65.10",
            "28",
            "com.google.android.apps.youtube.vr.oculus/1.65.10 (Linux; U; Android 12L; eureka-user Build/SQ3A.220605.009.A1) gzip",
            "Android VR 1.65",
            28,
        )
    };

    pub const ANDROID_VR_1_61: Self = Self {
        os_name: Some("Android"),
        os_version: Some("12"),
        device_make: Some("Oculus"),
        device_model: Some("Quest 3"),
        android_sdk_version: Some("32"),
        include_user_agent_in_context: true,
        use_music_player_endpoint: true,
        ..Self::base(
            "ANDROID_VR_1_61",
            "ANDROID_VR",
            "1.61.48",
            "28",
            "com.google.android.apps.youtube.vr.oculus/1.61.48 (Linux; U; Android 12; en_US; Quest 3; Build/SQ3A.220605.009.A1; Cronet/132.0.6808.3)",
            "Android VR 1.61",
            28,
        )
    };

    pub const ANDROID_VR_1_43: Self = Self {
        os_name: Some("Android"),
        os_version: Some("12"),
        device_make: Some("Oculus"),
        device_model: Some("Quest 3"),
        android_sdk_version: Some("32"),
        include_user_agent_in_context: true,
        use_music_player_endpoint: true,
        ..Self::base(
            "ANDROID_VR_1_43",
            "ANDROID_VR",
            "1.43.32",
            "28",
            "com.google.android.apps.youtube.vr.oculus/1.43.32 (Linux; U; Android 12; en_US; Quest 3; Build/SQ3A.220605.009.A1; Cronet/107.0.5284.2)",
            "Android VR 1.43",
            28,
        )
    };

    pub const VISIONOS_0_1: Self = Self {
        os_name: Some("VISION_OS"),
        os_version: Some("1.3"),
        device_make: Some("Apple"),
        device_model: Some("RealityDevice14,1"),
        platform: Some("MOBILE"),
        use_music_player_endpoint: true,
        ..Self::base(
            "VISIONOS_0_1",
            "VISIONOS",
            "0.1",
            "101",
            "Mozilla/5.0 (Macintosh; Intel Mac OS X 14_6) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.5 Safari/605.1.15",
            "visionOS 0.1",
            101,
        )
    };

    pub const VISIONOS: Self = Self {
        os_name: Some("visionOS"),
        os_version: Some("2.0"),
        device_make: Some("Apple"),
        device_model: Some("RealityDevice14,1"),
        ..Self::base(
            "VISIONOS",
            "VISIONOS",
            "0.2",
            "101",
            "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko)",
            "visionOS",
            101,
        )
    };

    pub const IOS: Self = Self {
        os_name: Some("iPhone"),
        os_version: Some("18.3.2.22D82"),
        device_make: Some("Apple"),
        device_model: Some("iPhone16,2"),
        include_user_agent_in_context: true,
        ..Self::base(
            "IOS",
            "IOS",
            "21.26.4",
            "5",
            "com.google.ios.youtube/21.26.4 (iPhone16,2; U; CPU iOS 18_3_2 like Mac OS X;)",
            "iOS",
            5,
        )
    };

    pub const IOS_SABR: Self = Self {
        id: "IOS_SABR",
        friendly_name: "iOS SABR",
        use_sabr: true,
        ..Self::IOS
    };

    pub const ANDROID: Self = Self {
        os_name: Some("Android"),
        os_version: Some("11"),
        android_sdk_version: Some("30"),
        include_user_agent_in_context: true,
        ..Self::base(
            "ANDROID",
            "ANDROID",
            "21.26.364",
            "3",
            "com.google.android.youtube/21.26.364 (Linux; U; Android 11) gzip",
            "Android",
            3,
        )
    };

    pub const ANDROID_SABR: Self = Self {
        id: "ANDROID_SABR",
        friendly_name: "Android SABR",
        use_sabr: true,
        ..Self::ANDROID
    };

    pub const ANDROID_MUSIC: Self = Self {
        os_name: Some("Android"),
        os_version: Some("11"),
        android_sdk_version: Some("30"),
        include_user_agent_in_context: true,
        ..Self::base(
            "ANDROID_MUSIC",
            "ANDROID_MUSIC",
            "5.34.51",
            "21",
            "com.google.android.apps.youtube.music/5.34.51 (Linux; U; Android 11) gzip",
            "Android Music",
            21,
        )
    };

    pub const TVHTML5: Self = Self {
        login_supported: true,
        use_signature_timestamp: true,
        use_web_po_tokens: true,
        include_user_agent_in_context: true,
        ..Self::base(
            "TVHTML5",
            "TVHTML5",
            "7.20260708.09.00",
            "7",
            "Mozilla/5.0 (ChromiumStylePlatform) Cobalt/Version",
            "TV HTML5",
            7,
        )
    };

    pub const TVHTML5_SIMPLY_EMBEDDED_PLAYER: Self = Self {
        login_supported: false,
        use_signature_timestamp: true,
        is_embedded: true,
        use_web_po_tokens: true,
        require_po_token: true,
        po_token_binding: Some(PoTokenBinding::VisitorData),
        ..Self::base(
            "TVHTML5_SIMPLY_EMBEDDED_PLAYER",
            "TVHTML5_SIMPLY_EMBEDDED_PLAYER",
            "2.0",
            "85",
            "Mozilla/5.0 (ChromiumStylePlatform) Cobalt/Version",
            "TVHTML5 Simply Embedded",
            85,
        )
    };

    pub const WEB_CREATOR: Self = Self {
        login_supported: true,
        login_required: true,
        use_signature_timestamp: true,
        ..Self::base(
            "WEB_CREATOR",
            "WEB_CREATOR",
            "1.20260205.00.00",
            "62",
            Self::USER_AGENT_WEB,
            "YouTube Studio Web",
            62,
        )
    };

    pub const ALL_PLAYBACK_CANDIDATES: &'static [&'static YouTubeClient] = &[
        &Self::VISIONOS_0_1,
        &Self::WEB_REMIX_SABR,
        &Self::WEB_SABR,
        &Self::MWEB_SABR,
        &Self::TVHTML5,
        &Self::WEB_REMIX,
        &Self::VISIONOS,
        &Self::MWEB,
        &Self::WEB,
        &Self::ANDROID_VR_1_65,
        &Self::ANDROID_VR_1_61,
        &Self::ANDROID_VR_1_43,
        &Self::WEB_EMBEDDED_PLAYER,
        &Self::IOS_SABR,
        &Self::ANDROID_SABR,
        &Self::IOS,
        &Self::ANDROID,
        &Self::TVHTML5_SIMPLY_EMBEDDED_PLAYER,
    ];

    pub fn find_by_id(id: &str) -> Option<&'static Self> {
        Self::ALL_PLAYBACK_CANDIDATES
            .iter()
            .copied()
            .find(|c| c.id == id)
            .or_else(|| {
                Self::ALL_PLAYBACK_CANDIDATES
                    .iter()
                    .copied()
                    .find(|c| c.client_name == id)
            })
    }

    /// Serializes InnerTube `context` JSON matching `Context.kt`.
    pub fn context_json(
        &self,
        locale: &YouTubeLocale,
        visitor_data: Option<&str>,
        on_behalf_of_user: Option<&str>,
    ) -> Value {
        let mut client_obj = Map::new();
        client_obj.insert("clientName".into(), json!(self.client_name));
        client_obj.insert("clientVersion".into(), json!(self.client_version));
        if self.include_user_agent_in_context {
            client_obj.insert("userAgent".into(), json!(self.user_agent));
        }
        if let Some(v) = self.os_name {
            client_obj.insert("osName".into(), json!(v));
        }
        if let Some(v) = self.os_version {
            client_obj.insert("osVersion".into(), json!(v));
        }
        if let Some(v) = self.device_make {
            client_obj.insert("deviceMake".into(), json!(v));
        }
        if let Some(v) = self.device_model {
            client_obj.insert("deviceModel".into(), json!(v));
        }
        if let Some(v) = self.android_sdk_version {
            client_obj.insert("androidSdkVersion".into(), json!(v));
        }
        if let Some(v) = self.platform {
            client_obj.insert("platform".into(), json!(v));
        }
        client_obj.insert(
            "gl".into(),
            locale.gl.as_ref().map_or(Value::Null, |g| json!(g)),
        );
        client_obj.insert(
            "hl".into(),
            locale.hl.as_ref().map_or(Value::Null, |h| json!(h)),
        );
        client_obj.insert(
            "visitorData".into(),
            visitor_data.map_or(Value::Null, |v| json!(v)),
        );

        let mut root = Map::new();
        root.insert("client".into(), Value::Object(client_obj));
        if self.is_embedded {
            root.insert(
                "thirdParty".into(),
                json!({ "embedUrl": "https://www.reddit.com/" }),
            );
        }
        root.insert(
            "request".into(),
            json!({
                "internalExperimentFlags": [],
                "useSsl": true
            }),
        );
        root.insert(
            "user".into(),
            json!({
                "lockedSafetyMode": false,
                "onBehalfOfUser": on_behalf_of_user
            }),
        );
        Value::Object(root)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtistTiny {
    pub id: Option<String>,
    pub name: String,
    #[serde(default)]
    pub thumbnail: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AlbumTiny {
    pub id: Option<String>,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SongItem {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub custom_title: Option<String>,
    #[serde(default)]
    pub custom_artist: Option<String>,
    #[serde(default)]
    pub thumbnail: Option<String>,
    #[serde(default)]
    pub artists: Vec<ArtistTiny>,
    #[serde(default)]
    pub album: Option<AlbumTiny>,
    #[serde(default)]
    pub duration: Option<i64>,
    #[serde(default)]
    pub is_explicit: bool,
    #[serde(default)]
    pub playlist_set_video_id: Option<String>,
    #[serde(default)]
    pub endpoint_params: Option<String>,
    #[serde(default)]
    pub library_add_token: Option<String>,
    #[serde(default)]
    pub library_remove_token: Option<String>,
    #[serde(default)]
    pub music_video_type: Option<String>,
    #[serde(default)]
    pub explicitness: Option<bool>,
    #[serde(default)]
    pub is_unavailable: bool,
    #[serde(default)]
    pub is_uploaded: bool,
    #[serde(default)]
    pub is_local: bool,
    #[serde(default)]
    pub year: Option<i32>,
    #[serde(default)]
    pub upload_entity_id: Option<String>,
    #[serde(default)]
    pub play_count_text: Option<String>,
    #[serde(default)]
    pub is_new: bool,
    #[serde(default)]
    pub podcast_id: Option<String>,
}

impl SongItem {
    pub fn is_video_song(&self) -> bool {
        matches!(
            self.music_video_type.as_deref(),
            Some(t) if t != MUSIC_VIDEO_TYPE_ATV && t != MUSIC_VIDEO_TYPE_PRIVATELY_OWNED_TRACK
        )
    }

    pub fn is_podcast(&self) -> bool {
        self.music_video_type.as_deref() == Some(MUSIC_VIDEO_TYPE_PODCAST_EPISODE)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AlbumItem {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub thumbnail: Option<String>,
    #[serde(default)]
    pub artists: Vec<ArtistTiny>,
    #[serde(default)]
    pub year: Option<i32>,
    #[serde(default)]
    pub is_explicit: bool,
    #[serde(default)]
    pub playlist_id: Option<String>,
    #[serde(default)]
    pub subtitle: Option<String>,
    #[serde(default)]
    pub is_unavailable: bool,
    #[serde(default)]
    pub is_uploaded: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtistItem {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub thumbnail: Option<String>,
    #[serde(default)]
    pub subscribers: Option<String>,
    #[serde(default)]
    pub monthly_listeners: Option<String>,
    #[serde(default)]
    pub channel_id: Option<String>,
    #[serde(default)]
    pub is_subscribed: bool,
    #[serde(default)]
    pub shuffle_endpoint_params: Option<String>,
    #[serde(default)]
    pub radio_endpoint_params: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistItem {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub thumbnail: Option<String>,
    #[serde(default)]
    pub author: Option<String>,
    #[serde(default)]
    pub author_id: Option<String>,
    #[serde(default)]
    pub author_thumbnail: Option<String>,
    #[serde(default)]
    pub song_count: Option<String>,
    #[serde(default)]
    pub view_count: Option<String>,
    #[serde(default)]
    pub duration_text: Option<String>,
    #[serde(default)]
    pub is_editable: bool,
    #[serde(default)]
    pub play_endpoint_params: Option<String>,
    #[serde(default)]
    pub shuffle_endpoint_params: Option<String>,
    #[serde(default)]
    pub radio_endpoint_params: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub is_local: bool,
    #[serde(default)]
    pub custom_thumbnail: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PodcastItem {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub thumbnail: Option<String>,
    #[serde(default)]
    pub author: Option<String>,
    #[serde(default)]
    pub channel_id: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EpisodeItem {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub thumbnail: Option<String>,
    #[serde(default)]
    pub author: Option<ArtistTiny>,
    #[serde(default)]
    pub podcast_id: Option<String>,
    #[serde(default)]
    pub publish_date_text: Option<String>,
    #[serde(default)]
    pub duration: Option<i64>,
    #[serde(default)]
    pub view_count_text: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub playlist_set_video_id: Option<String>,
    #[serde(default)]
    pub subtitle: Option<String>,
    #[serde(default)]
    pub duration_text: Option<String>,
    #[serde(default)]
    pub playback_progress_percent: Option<i32>,
    #[serde(default)]
    pub playback_position_ms: Option<i64>,
    #[serde(default)]
    pub is_unavailable: bool,
}

impl EpisodeItem {
    pub fn to_song_item(&self) -> SongItem {
        SongItem {
            id: self.id.clone(),
            title: self.title.clone(),
            custom_title: None,
            custom_artist: None,
            thumbnail: self.thumbnail.clone(),
            artists: self.author.clone().into_iter().collect(),
            album: None,
            duration: self.duration,
            is_explicit: false,
            playlist_set_video_id: self.playlist_set_video_id.clone(),
            endpoint_params: None,
            library_add_token: None,
            library_remove_token: None,
            music_video_type: Some(MUSIC_VIDEO_TYPE_PODCAST_EPISODE.into()),
            explicitness: None,
            is_unavailable: self.is_unavailable,
            is_uploaded: false,
            is_local: false,
            year: None,
            upload_entity_id: None,
            play_count_text: self.view_count_text.clone(),
            is_new: false,
            podcast_id: self.podcast_id.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowseItem {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub params: Option<String>,
    #[serde(default)]
    pub thumbnail: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum YTItem {
    Song(SongItem),
    Album(AlbumItem),
    Artist(ArtistItem),
    Playlist(PlaylistItem),
    Podcast(PodcastItem),
    Episode(EpisodeItem),
    Browse(BrowseItem),
}

impl YTItem {
    pub fn id(&self) -> &str {
        match self {
            Self::Song(s) => &s.id,
            Self::Album(a) => &a.id,
            Self::Artist(a) => &a.id,
            Self::Playlist(p) => &p.id,
            Self::Podcast(p) => &p.id,
            Self::Episode(e) => &e.id,
            Self::Browse(b) => &b.id,
        }
    }

    pub fn title(&self) -> &str {
        match self {
            Self::Song(s) => &s.title,
            Self::Album(a) => &a.title,
            Self::Artist(a) => &a.title,
            Self::Playlist(p) => &p.title,
            Self::Podcast(p) => &p.title,
            Self::Episode(e) => &e.title,
            Self::Browse(b) => &b.title,
        }
    }

    pub fn thumbnail(&self) -> Option<&str> {
        match self {
            Self::Song(s) => s.thumbnail.as_deref(),
            Self::Album(a) => a.thumbnail.as_deref(),
            Self::Artist(a) => a.thumbnail.as_deref(),
            Self::Playlist(p) => p.thumbnail.as_deref(),
            Self::Podcast(p) => p.thumbnail.as_deref(),
            Self::Episode(e) => e.thumbnail.as_deref(),
            Self::Browse(b) => b.thumbnail.as_deref(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Chip {
    pub title: String,
    #[serde(default)]
    pub params: Option<String>,
    #[serde(default)]
    pub browse_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HomeSection {
    pub title: String,
    #[serde(default)]
    pub browse_id: Option<String>,
    #[serde(default)]
    pub params: Option<String>,
    #[serde(default)]
    pub items: Vec<YTItem>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HomePageData {
    pub chips: Vec<Chip>,
    pub sections: Vec<HomeSection>,
    pub continuation: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowsePageData {
    pub title: Option<String>,
    pub sections: Vec<HomeSection>,
    pub continuation: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchSummary {
    pub title: String,
    pub items: Vec<YTItem>,
    #[serde(default)]
    pub is_top_result: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchSummaryPage {
    pub summaries: Vec<SearchSummary>,
    pub online_search_failed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum SearchFilter {
    Song,
    Video,
    Album,
    Artist,
    FeaturedPlaylist,
    CommunityPlaylist,
    Podcast,
    Episode,
    Profile,
}

impl SearchFilter {
    pub const ALL: &'static [Self] = &[
        Self::Song,
        Self::Video,
        Self::Album,
        Self::Artist,
        Self::FeaturedPlaylist,
        Self::CommunityPlaylist,
        Self::Podcast,
        Self::Episode,
        Self::Profile,
    ];

    pub fn params(self) -> &'static str {
        match self {
            Self::Song => "EgWKAQIIAWoKEAkQBRAKEAMQBA%3D%3D",
            Self::Video => "EgWKAQIQAWoKEAkQChAFEAMQBA%3D%3D",
            Self::Album => "EgWKAQIYAWoKEAkQChAFEAMQBA%3D%3D",
            Self::Artist => "EgWKAQIgAWoKEAkQChAFEAMQBA%3D%3D",
            Self::FeaturedPlaylist => "EgeKAQQoADgBagwQDhAKEAMQBRAJEAQ%3D",
            Self::CommunityPlaylist => "EgeKAQQoAEABagoQAxAEEAoQCRAF",
            Self::Podcast => "EgWKAQJQAWoKEAkQChAFEAMQBA%3D%3D",
            Self::Episode => "EgWKAQJIAWoKEAkQChAFEAMQBA%3D%3D",
            Self::Profile => "EgWKAQJYAWoSEAUQCRADEAQQEBAVEAoQDhAR",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountInfo {
    pub name: String,
    pub email: Option<String>,
    pub channel_handle: Option<String>,
    pub thumbnail_url: Option<String>,
    pub page_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YouTubeHistoryEntry {
    pub song: SongItem,
    pub played_text: String,
    pub feedback_token: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayerResponse {
    pub playability_status: PlayabilityStatus,
    #[serde(default)]
    pub streaming_data: Option<StreamingData>,
    #[serde(default)]
    pub video_details: Option<VideoDetails>,
    #[serde(default)]
    pub playback_tracking: Option<PlaybackTracking>,
    #[serde(default)]
    pub player_config: Option<PlayerConfig>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayabilityStatus {
    pub status: String,
    #[serde(default)]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamingData {
    #[serde(default, deserialize_with = "de_opt_lenient_format_vec")]
    pub formats: Option<Vec<Format>>,
    #[serde(default, deserialize_with = "de_lenient_format_vec")]
    pub adaptive_formats: Vec<Format>,
    #[serde(default, deserialize_with = "de_opt_i64_flexible")]
    pub expires_in_seconds: Option<i64>,
    #[serde(default)]
    pub hls_manifest_url: Option<String>,
    #[serde(default)]
    pub dash_manifest_url: Option<String>,
    #[serde(default)]
    pub server_abr_streaming_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Format {
    #[serde(default = "default_itag", deserialize_with = "de_i32_flexible")]
    pub itag: i32,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub signature_cipher: Option<String>,
    #[serde(default)]
    pub cipher: Option<String>,
    #[serde(default)]
    pub mime_type: String,
    #[serde(default, deserialize_with = "de_i64_flexible")]
    pub bitrate: i64,
    #[serde(default, deserialize_with = "de_opt_i64_flexible")]
    pub average_bitrate: Option<i64>,
    #[serde(default, deserialize_with = "de_opt_i32_flexible")]
    pub width: Option<i32>,
    #[serde(default, deserialize_with = "de_opt_i32_flexible")]
    pub height: Option<i32>,
    #[serde(default, deserialize_with = "de_opt_string_or_int")]
    pub last_modified: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string_or_int")]
    pub content_length: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string_or_int")]
    pub approx_duration_ms: Option<String>,
    #[serde(default)]
    pub quality: Option<String>,
    #[serde(default, deserialize_with = "de_opt_i32_flexible")]
    pub fps: Option<i32>,
    #[serde(default, deserialize_with = "de_opt_string_or_int")]
    pub audio_sample_rate: Option<String>,
    #[serde(default, deserialize_with = "de_opt_i32_flexible")]
    pub audio_channels: Option<i32>,
    #[serde(default, deserialize_with = "de_opt_f64_flexible")]
    pub loudness_db: Option<f64>,
    #[serde(default)]
    pub xtags: Option<String>,
    #[serde(default)]
    pub audio_track: Option<AudioTrack>,
    #[serde(default)]
    pub is_drc: Option<bool>,
}

fn default_itag() -> i32 {
    -1
}

impl Format {
    pub fn is_audio(&self) -> bool {
        self.mime_type.to_ascii_lowercase().starts_with("audio/")
    }

    pub fn has_audio_track(&self) -> bool {
        if self.is_audio() {
            return true;
        }
        let lower = self.mime_type.to_ascii_lowercase();
        self.is_video()
            && (lower.contains("mp4a")
                || lower.contains("opus")
                || lower.contains("vorbis")
                || lower.contains("ac-3")
                || lower.contains("ec-3")
                || lower.contains("flac"))
    }

    pub fn is_video(&self) -> bool {
        self.mime_type.to_ascii_lowercase().starts_with("video/")
    }

    pub fn content_length_bytes(&self) -> Option<u64> {
        self.content_length.as_deref()?.parse().ok()
    }

    pub fn sample_rate_hz(&self) -> Option<i32> {
        self.audio_sample_rate.as_deref()?.parse().ok()
    }

    pub fn codecs(&self) -> String {
        if let Some(pos) = self.mime_type.find("codecs=\"") {
            let rest = &self.mime_type[pos + 8..];
            if let Some(end) = rest.find('"') {
                return rest[..end].to_string();
            }
        }
        String::new()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioTrack {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub audio_is_default: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoDetails {
    pub video_id: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default, deserialize_with = "de_opt_string_or_int")]
    pub length_seconds: Option<String>,
    #[serde(default)]
    pub channel_id: Option<String>,
    #[serde(default)]
    pub author: Option<String>,
    #[serde(default)]
    pub is_live_content: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackTracking {
    #[serde(default)]
    pub videostats_playback_url: Option<TrackingUrl>,
    #[serde(default)]
    pub videostats_delayplay_url: Option<TrackingUrl>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackingUrl {
    pub base_url: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayerConfig {
    #[serde(default)]
    pub audio_config: Option<AudioConfig>,
    #[serde(default)]
    pub media_common_config: Option<MediaCommonConfig>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioConfig {
    #[serde(default, deserialize_with = "de_opt_f64_flexible")]
    pub loudness_db: Option<f64>,
    #[serde(default, deserialize_with = "de_opt_f64_flexible")]
    pub perceptual_loudness_db: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaCommonConfig {
    #[serde(default)]
    pub media_ustreamer_request_config: Option<MediaUstreamerRequestConfig>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaUstreamerRequestConfig {
    #[serde(default)]
    pub video_playback_ustreamer_config: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContentHints {
    pub explicit: bool,
    pub kids: bool,
    pub age_restricted: bool,
    pub live: bool,
    pub uploaded: bool,
    pub want_video: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamTransport {
    DirectUrl {
        url: String,
    },
    Sabr {
        server_abr_url: String,
        bootstrap: Box<crate::sabr::SabrBootstrap>,
        prefetched: Option<Box<crate::sabr::SabrPrefetch>>,
    },
    Hls {
        manifest_url: String,
    },
}

#[derive(Debug, Clone)]
pub struct ExtractedStream {
    pub client_id: String,
    pub client_name: String,
    pub user_agent: String,
    pub format: Format,
    pub transport: StreamTransport,
    pub video_stream_url: Option<String>,
    pub video_details: Option<VideoDetails>,
    pub loudness_db: Option<f64>,
    pub perceptual_loudness_db: Option<f64>,
    pub expires_in_seconds: Option<i64>,
    pub po_token: Option<String>,
}

fn value_to_i64(v: &Value) -> Option<i64> {
    match v {
        Value::Number(n) => n
            .as_i64()
            .or_else(|| n.as_u64().and_then(|u| i64::try_from(u).ok()))
            .or_else(|| n.as_f64().map(|f| f as i64)),
        Value::String(s) => s.trim().parse::<i64>().ok(),
        _ => None,
    }
}

fn value_to_f64(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse::<f64>().ok(),
        _ => None,
    }
}

fn de_opt_i64_flexible<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<i64>, D::Error> {
    let opt = Option::<Value>::deserialize(deserializer)?;
    Ok(opt.and_then(|v| value_to_i64(&v)))
}

fn de_i64_flexible<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<i64, D::Error> {
    let v = Option::<Value>::deserialize(deserializer)?;
    Ok(v.and_then(|x| value_to_i64(&x)).unwrap_or(0))
}

fn de_i32_flexible<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<i32, D::Error> {
    let v = Option::<Value>::deserialize(deserializer)?;
    Ok(v.and_then(|x| value_to_i64(&x))
        .and_then(|n| i32::try_from(n).ok())
        .unwrap_or_else(default_itag))
}

fn de_opt_i32_flexible<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<i32>, D::Error> {
    let opt = Option::<Value>::deserialize(deserializer)?;
    Ok(opt.and_then(|v| value_to_i64(&v).and_then(|n| i32::try_from(n).ok())))
}

fn de_opt_f64_flexible<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<f64>, D::Error> {
    let opt = Option::<Value>::deserialize(deserializer)?;
    Ok(opt.and_then(|v| value_to_f64(&v)))
}

fn de_opt_string_or_int<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<String>, D::Error> {
    let opt = Option::<Value>::deserialize(deserializer)?;
    Ok(opt.and_then(|v| match v {
        Value::String(s) if !s.is_empty() => Some(s),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }))
}

fn de_lenient_format_vec<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<Format>, D::Error> {
    let items = Option::<Vec<Value>>::deserialize(deserializer)?.unwrap_or_default();
    Ok(items
        .into_iter()
        .filter_map(|v| serde_json::from_value::<Format>(v).ok())
        .collect())
}

fn de_opt_lenient_format_vec<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Vec<Format>>, D::Error> {
    let opt = Option::<Vec<Value>>::deserialize(deserializer)?;
    Ok(opt.map(|items| {
        items
            .into_iter()
            .filter_map(|v| serde_json::from_value::<Format>(v).ok())
            .collect()
    }))
}
