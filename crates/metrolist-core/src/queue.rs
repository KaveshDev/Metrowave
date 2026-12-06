use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use metrolist_innertube::models::SongItem;
use metrolist_settings::RepeatMode;
use metrolist_settings::properties::atomic_write_bytes;
use serde::{Deserialize, Serialize};

use crate::error::Result;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueEntry {
    pub key: u64,
    pub song: SongItem,
    pub source_title: Option<String>,
    pub is_recommendation: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersistedQueueState {
    pub original_entries: Vec<QueueEntry>,
    pub displayed_order: Vec<u64>,
    pub current_index: isize,
    pub repeat_mode: i32,
    pub is_shuffled: bool,
    pub locked: bool,
    pub source_title: Option<String>,
    pub playlist_id: Option<String>,
    pub continuation: Option<String>,
    pub position_ms: i64,
}

/// Manages queue ordering, legacy/modern shuffle, repeat modes, radio continuations, and persistence.
#[derive(Debug, Clone)]
pub struct MusicQueue {
    next_key: u64,
    original: Vec<QueueEntry>,
    displayed: Vec<QueueEntry>,
    current_index: Option<usize>,
    repeat_mode: RepeatMode,
    is_shuffled: bool,
    locked: bool,
    pub source_title: Option<String>,
    pub playlist_id: Option<String>,
    pub continuation: Option<String>,
}

impl Default for MusicQueue {
    fn default() -> Self {
        Self::new()
    }
}

impl MusicQueue {
    pub fn new() -> Self {
        Self {
            next_key: 1,
            original: Vec::new(),
            displayed: Vec::new(),
            current_index: None,
            repeat_mode: RepeatMode::OFF,
            is_shuffled: false,
            locked: false,
            source_title: None,
            playlist_id: None,
            continuation: None,
        }
    }

    pub fn items(&self) -> &[QueueEntry] {
        &self.displayed
    }

    pub fn current_index(&self) -> Option<usize> {
        self.current_index.filter(|&i| i < self.displayed.len())
    }

    pub fn current(&self) -> Option<&QueueEntry> {
        self.current_index().and_then(|i| self.displayed.get(i))
    }

    pub fn repeat_mode(&self) -> RepeatMode {
        self.repeat_mode
    }

    pub fn set_repeat_mode(&mut self, mode: RepeatMode) {
        self.repeat_mode = mode;
    }

    pub fn cycle_repeat(&mut self) -> RepeatMode {
        self.repeat_mode = match self.repeat_mode {
            RepeatMode::OFF => RepeatMode::ALL,
            RepeatMode::ALL => RepeatMode::ONE,
            RepeatMode::ONE => RepeatMode::OFF,
        };
        self.repeat_mode
    }

    pub fn is_shuffled(&self) -> bool {
        self.is_shuffled
    }

    pub fn is_locked(&self) -> bool {
        self.locked
    }

    pub fn set_locked(&mut self, locked: bool) {
        self.locked = locked;
    }

    pub fn can_previous(&self) -> bool {
        match self.current_index() {
            Some(i) => i > 0 || (self.repeat_mode == RepeatMode::ALL && self.displayed.len() > 1),
            None => false,
        }
    }

    pub fn can_next(&self) -> bool {
        match self.current_index() {
            Some(i) => {
                i + 1 < self.displayed.len()
                    || (self.repeat_mode != RepeatMode::OFF && !self.displayed.is_empty())
            }
            None => false,
        }
    }

    fn alloc_entry(
        &mut self,
        song: SongItem,
        source_title: Option<String>,
        is_recommendation: bool,
    ) -> QueueEntry {
        let key = self.next_key;
        self.next_key += 1;
        QueueEntry {
            key,
            song,
            source_title,
            is_recommendation,
        }
    }

    pub fn play_list(
        &mut self,
        songs: Vec<SongItem>,
        start_index: usize,
        source_title: Option<String>,
        playlist_id: Option<String>,
    ) {
        self.original.clear();
        self.displayed.clear();
        self.is_shuffled = false;
        self.source_title = source_title.clone();
        self.playlist_id = playlist_id;
        self.continuation = None;

        let mut target_song_idx = None;
        let mut playable_pos = 0usize;
        for (raw_idx, song) in songs.into_iter().enumerate() {
            if song.is_unavailable {
                continue;
            }
            if raw_idx >= start_index && target_song_idx.is_none() {
                target_song_idx = Some(playable_pos);
            }
            let entry = self.alloc_entry(song, source_title.clone(), false);
            self.original.push(entry.clone());
            self.displayed.push(entry);
            playable_pos += 1;
        }

        self.current_index = if self.displayed.is_empty() {
            None
        } else {
            Some(target_song_idx.unwrap_or(0).min(self.displayed.len() - 1))
        };
    }

    pub fn enqueue_next(&mut self, songs: Vec<SongItem>, source_title: Option<String>) {
        if songs.is_empty() {
            return;
        }
        let insert_at = self
            .current_index()
            .map(|i| i + 1)
            .unwrap_or(self.displayed.len());
        let entries: Vec<QueueEntry> = songs
            .into_iter()
            .filter(|s| !s.is_unavailable)
            .map(|s| self.alloc_entry(s, source_title.clone(), false))
            .collect();
        for (offset, entry) in entries.iter().enumerate() {
            self.displayed.insert(insert_at + offset, entry.clone());
            self.original.push(entry.clone());
        }
        if self.current_index.is_none() && !self.displayed.is_empty() {
            self.current_index = Some(0);
        }
    }

    pub fn enqueue_end(&mut self, songs: Vec<SongItem>, source_title: Option<String>) {
        self.append_inner(songs, source_title, false);
    }

    pub fn append_recommendations(&mut self, songs: Vec<SongItem>, continuation: Option<String>) {
        self.continuation = continuation;
        let existing_ids: std::collections::HashSet<String> =
            self.displayed.iter().map(|e| e.song.id.clone()).collect();
        let mut seen = existing_ids;
        let filtered: Vec<SongItem> = songs
            .into_iter()
            .filter(|s| !s.is_unavailable && seen.insert(s.id.clone()))
            .collect();
        self.append_inner(filtered, Some("Up Next (Radio)".into()), true);
    }

    fn append_inner(
        &mut self,
        songs: Vec<SongItem>,
        source_title: Option<String>,
        is_recommendation: bool,
    ) {
        for song in songs.into_iter().filter(|s| !s.is_unavailable) {
            let entry = self.alloc_entry(song, source_title.clone(), is_recommendation);
            self.displayed.push(entry.clone());
            self.original.push(entry);
        }
        if self.current_index.is_none() && !self.displayed.is_empty() {
            self.current_index = Some(0);
        }
    }

    pub fn move_item(&mut self, from: usize, to: usize) {
        if from >= self.displayed.len() || to >= self.displayed.len() || from == to {
            return;
        }
        let cur_key = self.current().map(|e| e.key);
        let item = self.displayed.remove(from);
        self.displayed.insert(to, item);
        if !self.is_shuffled {
            self.original = self.displayed.clone();
        }
        self.current_index = cur_key.and_then(|k| self.displayed.iter().position(|e| e.key == k));
    }

    pub fn remove_at(&mut self, index: usize) -> Option<QueueEntry> {
        if index >= self.displayed.len() {
            return None;
        }
        let removed = self.displayed.remove(index);
        self.original.retain(|e| e.key != removed.key);
        self.current_index = match self.current_index {
            None => None,
            Some(_) if self.displayed.is_empty() => None,
            Some(c) if index < c => Some(c - 1),
            Some(c) if index == c => Some(c.min(self.displayed.len() - 1)),
            Some(c) => Some(c),
        };
        Some(removed)
    }

    pub fn clear(&mut self) {
        self.original.clear();
        self.displayed.clear();
        self.current_index = None;
        self.is_shuffled = false;
        self.continuation = None;
    }

    pub fn jump_to(&mut self, index: usize) -> Option<&QueueEntry> {
        if index < self.displayed.len() {
            self.current_index = Some(index);
            self.displayed.get(index)
        } else {
            None
        }
    }

    pub fn step_next(&mut self) -> Option<&QueueEntry> {
        let len = self.displayed.len();
        if len == 0 {
            return None;
        }
        let cur = self.current_index().unwrap_or(0);
        let next = match self.repeat_mode {
            RepeatMode::ONE => Some(cur),
            RepeatMode::ALL => Some((cur + 1) % len),
            RepeatMode::OFF => (cur + 1 < len).then_some(cur + 1),
        }?;
        self.current_index = Some(next);
        self.displayed.get(next)
    }

    pub fn step_previous(&mut self) -> Option<&QueueEntry> {
        let len = self.displayed.len();
        if len == 0 {
            return None;
        }
        let cur = self.current_index().unwrap_or(0);
        let prev = if cur > 0 {
            cur - 1
        } else if self.repeat_mode == RepeatMode::ALL {
            len - 1
        } else {
            0
        };
        self.current_index = Some(prev);
        self.displayed.get(prev)
    }

    /// Toggles shuffle matching `MusicQueue.toggleShuffle` (modern preserves history; legacy restores full original order).
    pub fn toggle_shuffle(&mut self, legacy_shuffle: bool) {
        if self.displayed.is_empty() {
            return;
        }
        let cur_key = self.current().map(|e| e.key);
        if self.is_shuffled && legacy_shuffle {
            self.displayed = self.original.clone();
            self.is_shuffled = false;
            self.current_index =
                cur_key.and_then(|k| self.displayed.iter().position(|e| e.key == k));
            return;
        }

        let cur = self.current_index();
        let prefix: Vec<QueueEntry> = if !legacy_shuffle || self.is_shuffled {
            let take_n = cur.map(|c| c + 1).unwrap_or(0);
            self.displayed.iter().take(take_n).cloned().collect()
        } else {
            cur.and_then(|c| self.displayed.get(c).cloned())
                .into_iter()
                .collect()
        };

        let retained_keys: std::collections::HashSet<u64> = prefix.iter().map(|e| e.key).collect();
        let upcoming: Vec<QueueEntry> = self
            .original
            .iter()
            .filter(|e| !retained_keys.contains(&e.key))
            .cloned()
            .collect();

        self.is_shuffled = !self.is_shuffled;
        let mut next_displayed = prefix;
        if self.is_shuffled {
            let (mut recs, mut explicit): (Vec<QueueEntry>, Vec<QueueEntry>) =
                upcoming.into_iter().partition(|e| e.is_recommendation);
            fisher_yates_shuffle(&mut explicit);
            fisher_yates_shuffle(&mut recs);
            next_displayed.extend(explicit);
            next_displayed.extend(recs);
        } else {
            next_displayed.extend(upcoming);
            self.original = next_displayed.clone();
        }
        self.displayed = next_displayed;
        self.current_index = if cur.is_some() {
            cur_key.and_then(|k| self.displayed.iter().position(|e| e.key == k))
        } else {
            (!self.displayed.is_empty()).then_some(0)
        };
    }

    pub fn snapshot(&self, position_ms: i64) -> PersistedQueueState {
        PersistedQueueState {
            original_entries: self.original.clone(),
            displayed_order: self.displayed.iter().map(|e| e.key).collect(),
            current_index: self.current_index.map(|i| i as isize).unwrap_or(-1),
            repeat_mode: self.repeat_mode.ordinal(),
            is_shuffled: self.is_shuffled,
            locked: self.locked,
            source_title: self.source_title.clone(),
            playlist_id: self.playlist_id.clone(),
            continuation: self.continuation.clone(),
            position_ms,
        }
    }

    pub fn restore(&mut self, state: PersistedQueueState) {
        self.original = state.original_entries;
        self.next_key = self.original.iter().map(|e| e.key).max().unwrap_or(0) + 1;
        let by_key: std::collections::HashMap<u64, QueueEntry> =
            self.original.iter().map(|e| (e.key, e.clone())).collect();
        let ordered: Vec<QueueEntry> = state
            .displayed_order
            .iter()
            .filter_map(|k| by_key.get(k).cloned())
            .collect();
        self.displayed = if ordered.is_empty() {
            self.original.clone()
        } else {
            ordered
        };
        self.is_shuffled = state.is_shuffled && !self.displayed.is_empty();
        self.repeat_mode = RepeatMode::from_ordinal(state.repeat_mode).unwrap_or(RepeatMode::OFF);
        self.locked = state.locked;
        self.source_title = state.source_title;
        self.playlist_id = state.playlist_id;
        self.continuation = state.continuation;
        self.current_index =
            if state.current_index >= 0 && (state.current_index as usize) < self.displayed.len() {
                Some(state.current_index as usize)
            } else if !self.displayed.is_empty() {
                Some(0)
            } else {
                None
            };
    }

    pub fn save_to_file(&self, path: &Path, position_ms: i64) -> Result<()> {
        let json = serde_json::to_vec(&self.snapshot(position_ms))?;
        atomic_write_bytes(path, &json, false)?;
        Ok(())
    }

    pub fn load_from_file(path: &Path) -> Option<(Self, i64)> {
        let data = fs::read(path).ok()?;
        let state: PersistedQueueState = serde_json::from_slice(&data).ok()?;
        let pos = state.position_ms;
        let mut q = Self::new();
        q.restore(state);
        Some((q, pos))
    }
}

fn fisher_yates_shuffle<T>(slice: &mut [T]) {
    if slice.len() <= 1 {
        return;
    }
    for i in (1..slice.len()).rev() {
        let mut buf = [0u8; 8];
        let _ = getrandom::fill(&mut buf);
        let j = (u64::from_le_bytes(buf) as usize) % (i + 1);
        slice.swap(i, j);
    }
}

#[derive(Debug, Clone, Default)]
pub struct SleepTimer {
    deadline: Option<Instant>,
    stop_after_current_song: bool,
}

impl SleepTimer {
    pub fn start_minutes(&mut self, minutes: u64) {
        self.deadline = Some(Instant::now() + Duration::from_secs(minutes * 60));
        self.stop_after_current_song = false;
    }

    pub fn start_end_of_song(&mut self) {
        self.deadline = None;
        self.stop_after_current_song = true;
    }

    pub fn cancel(&mut self) {
        self.deadline = None;
        self.stop_after_current_song = false;
    }

    pub fn is_active(&self) -> bool {
        self.deadline.is_some() || self.stop_after_current_song
    }

    pub fn stop_on_song_end(&self) -> bool {
        self.stop_after_current_song
    }

    pub fn remaining(&self) -> Option<Duration> {
        self.deadline
            .map(|d| d.saturating_duration_since(Instant::now()))
    }

    /// Returns `(should_pause_now, fade_gain_0_to_1)` applying a smooth 10 s fade before deadline.
    pub fn poll_fade_and_expiry(&mut self) -> (bool, f32) {
        let Some(deadline) = self.deadline else {
            return (false, 1.0);
        };
        let now = Instant::now();
        if now >= deadline {
            self.deadline = None;
            return (true, 1.0);
        }
        let rem = deadline.duration_since(now).as_secs_f32();
        let gain = if rem < 10.0 {
            (rem / 10.0).clamp(0.05, 1.0)
        } else {
            1.0
        };
        (false, gain)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(id: &str) -> SongItem {
        SongItem {
            id: id.into(),
            title: format!("Track {id}"),
            custom_title: None,
            custom_artist: None,
            thumbnail: None,
            artists: Vec::new(),
            album: None,
            duration: Some(180),
            is_explicit: false,
            playlist_set_video_id: None,
            endpoint_params: None,
            library_add_token: None,
            library_remove_token: None,
            music_video_type: None,
            explicitness: None,
            is_unavailable: false,
            is_uploaded: false,
            is_local: false,
            year: None,
            upload_entity_id: None,
            play_count_text: None,
            is_new: false,
            podcast_id: None,
        }
    }

    #[test]
    fn append_recommendations_dedups_current_and_existing_and_advances() {
        let mut q = MusicQueue::new();
        q.play_list(vec![song("s1"), song("s2")], 0, Some("Search".into()), None);
        q.append_recommendations(
            vec![song("s1"), song("s2"), song("s3"), song("s3"), song("s4")],
            Some("cont-1".into()),
        );

        let ids: Vec<String> = q.items().iter().map(|e| e.song.id.clone()).collect();
        assert_eq!(ids, vec!["s1", "s2", "s3", "s4"]);
        assert_eq!(q.continuation.as_deref(), Some("cont-1"));
        assert_eq!(q.step_next().map(|e| e.song.id.clone()), Some("s2".into()));
        assert_eq!(q.step_next().map(|e| e.song.id.clone()), Some("s3".into()));
    }
}
