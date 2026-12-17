package com.kavesh.metrowave.ui.screens

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.PlaylistAdd
import androidx.compose.material.icons.filled.Bedtime
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.Download
import androidx.compose.material.icons.filled.Favorite
import androidx.compose.material.icons.filled.KeyboardArrowDown
import androidx.compose.material.icons.filled.LibraryAdd
import androidx.compose.material.icons.filled.Pause
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material.icons.filled.Repeat
import androidx.compose.material.icons.filled.RepeatOne
import androidx.compose.material.icons.filled.Shuffle
import androidx.compose.material.icons.filled.SkipNext
import androidx.compose.material.icons.filled.SkipPrevious
import androidx.compose.material.icons.filled.Translate
import androidx.compose.material.icons.outlined.FavoriteBorder
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.FilledIconButton
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Slider
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Tab
import androidx.compose.material3.TabRow
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.kavesh.metrowave.model.SongItem
import com.kavesh.metrowave.ui.components.ArtworkThumb
import com.kavesh.metrowave.ui.components.formatDurationMs
import com.kavesh.metrowave.viewmodel.MetrowaveUiState
import com.kavesh.metrowave.viewmodel.MetrowaveViewModel

@Composable
fun MiniPlayerBar(
    song: SongItem,
    state: MetrowaveUiState,
    onOpenSheet: () -> Unit,
    onTogglePlayPause: () -> Unit,
    onSkipNext: () -> Unit,
) {
    val progress = if (state.durationMs > 0L) {
        (state.positionMs.toFloat() / state.durationMs.toFloat()).coerceIn(0f, 1f)
    } else 0f

    Surface(
        tonalElevation = 4.dp,
        color = MaterialTheme.colorScheme.surfaceContainerHigh,
        modifier = Modifier
            .fillMaxWidth()
            .clickable(onClick = onOpenSheet),
    ) {
        Column {
            LinearProgressIndicator(
                progress = { progress },
                modifier = Modifier.fillMaxWidth().height(2.dp),
            )
            Row(
                modifier = Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                ArtworkThumb(url = song.thumbnail, contentDescription = song.displayTitle(), modifier = Modifier.size(44.dp))
                Spacer(Modifier.width(12.dp))
                Column(Modifier.weight(1f)) {
                    Text(
                        song.displayTitle(),
                        style = MaterialTheme.typography.bodyMedium,
                        fontWeight = FontWeight.SemiBold,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                    Text(
                        song.displayArtists(),
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
                if (state.isBuffering) {
                    CircularProgressIndicator(modifier = Modifier.size(22.dp), strokeWidth = 2.dp)
                } else {
                    IconButton(onClick = onTogglePlayPause) {
                        Icon(
                            if (state.isPlaying) Icons.Default.Pause else Icons.Default.PlayArrow,
                            contentDescription = "Play or pause",
                        )
                    }
                }
                IconButton(onClick = onSkipNext, enabled = state.queue.canNext) {
                    Icon(Icons.Default.SkipNext, contentDescription = "Next track")
                }
            }
        }
    }
}

@Composable
fun FullPlayerOverlay(
    song: SongItem,
    state: MetrowaveUiState,
    vm: MetrowaveViewModel,
    onAddToPlaylist: (SongItem) -> Unit,
) {
    var showSleepDialog by remember { mutableStateOf(false) }

    Surface(
        modifier = Modifier.fillMaxSize(),
        color = MaterialTheme.colorScheme.background,
    ) {
        Column(
            modifier = Modifier
                .fillMaxSize()
                .statusBarsPadding()
                .navigationBarsPadding(),
        ) {
            Row(
                modifier = Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 6.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                IconButton(onClick = { vm.setPlayerSheetOpen(false) }) {
                    Icon(Icons.Default.KeyboardArrowDown, contentDescription = "Minimize player")
                }
                Text(
                    text = state.queue.sourceTitle ?: "Now Playing",
                    style = MaterialTheme.typography.titleSmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.weight(1f),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                IconButton(onClick = { showSleepDialog = true }) {
                    Icon(
                        Icons.Default.Bedtime,
                        contentDescription = "Sleep Timer",
                        tint = if (state.sleepTimer.active) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }

            TabRow(selectedTabIndex = state.playerTabIndex) {
                listOf("Player", "Lyrics", "Queue", "Equalizer").forEachIndexed { idx, label ->
                    Tab(
                        selected = state.playerTabIndex == idx,
                        onClick = { vm.setPlayerTab(idx) },
                        text = { Text(label) },
                    )
                }
            }

            AnimatedContent(
                targetState = state.playerTabIndex,
                transitionSpec = {
                    fadeIn(tween(180, easing = FastOutSlowInEasing))
                        .togetherWith(fadeOut(tween(140)))
                },
                label = "playerTabTransition",
                modifier = Modifier.weight(1f),
            ) { tabIdx ->
                when (tabIdx) {
                    0 -> PlayerMainTab(song, state, vm, onAddToPlaylist)
                    1 -> LyricsTab(state, vm)
                    2 -> QueueTab(state, vm)
                    else -> EqualizerTab(state, vm)
                }
            }
        }
    }

    if (showSleepDialog) {
        AlertDialog(
            onDismissRequest = { showSleepDialog = false },
            title = { Text("Sleep Timer") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    if (state.sleepTimer.active) {
                        val desc = if (state.sleepTimer.stopOnSongEnd) "Stops after current track"
                        else "Remaining: ${state.sleepTimer.remainingSeconds ?: 0}s"
                        Text(desc, color = MaterialTheme.colorScheme.primary)
                    }
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        listOf(10L, 20L, 30L, 60L).forEach { mins ->
                            OutlinedButton(onClick = {
                                vm.updateSleepTimer("start", mins)
                                showSleepDialog = false
                            }) { Text("${mins}m") }
                        }
                    }
                    OutlinedButton(onClick = {
                        vm.updateSleepTimer("endOfSong")
                        showSleepDialog = false
                    }, modifier = Modifier.fillMaxWidth()) { Text("Stop after current song") }
                    if (state.sleepTimer.active) {
                        TextButton(onClick = {
                            vm.updateSleepTimer("cancel")
                            showSleepDialog = false
                        }) { Text("Cancel sleep timer", color = MaterialTheme.colorScheme.error) }
                    }
                }
            },
            confirmButton = {
                TextButton(onClick = { showSleepDialog = false }) { Text("Close") }
            },
        )
    }
}

@Composable
private fun PlayerMainTab(
    song: SongItem,
    state: MetrowaveUiState,
    vm: MetrowaveViewModel,
    onAddToPlaylist: (SongItem) -> Unit,
) {
    var dragging by remember { mutableStateOf(false) }
    var dragPos by remember { mutableFloatStateOf(0f) }
    val dur = state.durationMs.coerceAtLeast(1L).toFloat()
    val shownPos = if (dragging) dragPos else state.positionMs.toFloat().coerceIn(0f, dur)

    val artScale by animateFloatAsState(
        targetValue = if (state.isPlaying) 1f else 0.93f,
        animationSpec = spring(
            dampingRatio = Spring.DampingRatioMediumBouncy,
            stiffness = Spring.StiffnessLow,
        ),
        label = "playerArtScale",
    )

    Column(
        modifier = Modifier.fillMaxSize().padding(20.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.SpaceBetween,
    ) {
        ArtworkThumb(
            url = song.thumbnail,
            contentDescription = song.displayTitle(),
            modifier = Modifier
                .fillMaxWidth(0.84f)
                .aspectRatio(1f)
                .graphicsLayer {
                    scaleX = artScale
                    scaleY = artScale
                }
                .clip(RoundedCornerShape(18.dp)),
        )

        Column(Modifier.fillMaxWidth()) {
            Text(
                text = song.displayTitle(),
                style = MaterialTheme.typography.headlineSmall,
                fontWeight = FontWeight.Bold,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            Text(
                text = song.displayArtists(),
                style = MaterialTheme.typography.bodyLarge,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            Spacer(Modifier.height(10.dp))
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceEvenly) {
                IconButton(onClick = { vm.toggleLike(song) }) {
                    val liked = state.likedIds.contains(song.id)
                    Icon(
                        if (liked) Icons.Filled.Favorite else Icons.Outlined.FavoriteBorder,
                        contentDescription = "Like",
                        tint = if (liked) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                IconButton(onClick = { vm.toggleLibrary(song) }) {
                    Icon(Icons.Default.LibraryAdd, contentDescription = "Save to library")
                }
                IconButton(onClick = { onAddToPlaylist(song) }) {
                    Icon(Icons.AutoMirrored.Filled.PlaylistAdd, contentDescription = "Add to playlist")
                }
                IconButton(onClick = { vm.downloadSong(song) }) {
                    Icon(Icons.Default.Download, contentDescription = "Download")
                }
            }
        }

        Column(Modifier.fillMaxWidth()) {
            Slider(
                value = shownPos,
                onValueChange = {
                    dragging = true
                    dragPos = it
                },
                onValueChangeFinished = {
                    vm.seekTo(dragPos.toLong())
                    dragging = false
                },
                valueRange = 0f..dur,
            )
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                Text(formatDurationMs(shownPos.toLong()), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                Text(formatDurationMs(state.durationMs), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            Spacer(Modifier.height(8.dp))
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceEvenly,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                IconButton(onClick = { vm.toggleShuffle() }) {
                    Icon(
                        Icons.Default.Shuffle,
                        contentDescription = "Shuffle",
                        tint = if (state.queue.isShuffled) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                IconButton(onClick = { vm.skipPrevious() }) {
                    Icon(Icons.Default.SkipPrevious, contentDescription = "Previous", modifier = Modifier.size(34.dp))
                }
                FilledIconButton(
                    onClick = { vm.togglePlayPause() },
                    shape = CircleShape,
                    modifier = Modifier.size(64.dp),
                ) {
                    Icon(
                        if (state.isPlaying) Icons.Default.Pause else Icons.Default.PlayArrow,
                        contentDescription = "Play or pause",
                        modifier = Modifier.size(34.dp),
                    )
                }
                IconButton(onClick = { vm.skipNext() }, enabled = state.queue.canNext) {
                    Icon(Icons.Default.SkipNext, contentDescription = "Next", modifier = Modifier.size(34.dp))
                }
                IconButton(onClick = { vm.cycleRepeat() }) {
                    val icon = if (state.queue.repeatMode == 2) Icons.Default.RepeatOne else Icons.Default.Repeat
                    Icon(
                        icon,
                        contentDescription = "Repeat",
                        tint = if (state.queue.repeatMode != 0) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
        }
    }
}

@Composable
private fun LyricsTab(state: MetrowaveUiState, vm: MetrowaveViewModel) {
    val lyr = state.lyrics
    val listState = rememberLazyListState()
    val lines = lyr?.lines.orEmpty()
    val activeIdx = remember(state.positionMs, lines) {
        val adj = state.positionMs + (lyr?.offsetMs ?: 0)
        lines.indexOfLast { it.time <= adj }
    }

    LaunchedEffect(activeIdx) {
        if (activeIdx >= 0 && lines.isNotEmpty()) {
            listState.animateScrollToItem((activeIdx - 2).coerceAtLeast(0))
        }
    }

    Column(Modifier.fillMaxSize()) {
        Row(
            modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                text = lyr?.provider?.let { "Provider: $it" } ?: "Lyrics",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.weight(1f),
            )
            IconButton(onClick = { vm.translateCurrentLyrics() }, enabled = lyr != null) {
                Icon(Icons.Default.Translate, contentDescription = "Translate lyrics")
            }
            IconButton(onClick = { vm.fetchLyricsForCurrent(true) }) {
                Icon(Icons.Default.Refresh, contentDescription = "Refresh lyrics")
            }
        }
        if (state.lyricsLoading) {
            Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                CircularProgressIndicator()
            }
        } else if (lines.isEmpty()) {
            Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                Text("No lyrics found for this track.", color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        } else {
            LazyColumn(
                state = listState,
                contentPadding = PaddingValues(20.dp),
                verticalArrangement = Arrangement.spacedBy(14.dp),
            ) {
                itemsIndexed(lines, key = { i, l -> "${l.time}_$i" }) { idx, line ->
                    val active = idx == activeIdx
                    Column(
                        modifier = Modifier
                            .fillMaxWidth()
                            .clip(RoundedCornerShape(8.dp))
                            .clickable { vm.seekTo(line.time) }
                            .padding(vertical = 4.dp),
                    ) {
                        Text(
                            text = line.text,
                            style = if (active) MaterialTheme.typography.titleLarge else MaterialTheme.typography.titleMedium,
                            fontWeight = if (active) FontWeight.Bold else FontWeight.Normal,
                            color = if (active) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                        if (!line.romanizedText.isNullOrBlank()) {
                            Text(
                                text = line.romanizedText,
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.tertiary,
                            )
                        }
                        if (!line.translatedText.isNullOrBlank()) {
                            Text(
                                text = line.translatedText,
                                style = MaterialTheme.typography.bodyMedium,
                                color = MaterialTheme.colorScheme.secondary,
                            )
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun QueueTab(state: MetrowaveUiState, vm: MetrowaveViewModel) {
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 24.dp)) {
        itemsIndexed(state.queue.entries, key = { _, e -> e.key }) { idx, entry ->
            val current = idx == state.queue.currentIndex
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .clickable { vm.jumpToQueueIndex(idx) }
                    .background(if (current) MaterialTheme.colorScheme.primaryContainer.copy(alpha = 0.25f) else MaterialTheme.colorScheme.background)
                    .padding(horizontal = 16.dp, vertical = 10.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                ArtworkThumb(url = entry.song.thumbnail, contentDescription = entry.song.displayTitle(), modifier = Modifier.size(44.dp))
                Spacer(Modifier.width(12.dp))
                Column(Modifier.weight(1f)) {
                    Text(
                        entry.song.displayTitle(),
                        fontWeight = if (current) FontWeight.SemiBold else FontWeight.Normal,
                        color = if (current) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurface,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                    Text(entry.song.displayArtists(), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1)
                }
                IconButton(onClick = { vm.removeFromQueue(idx) }) {
                    Icon(Icons.Default.Close, contentDescription = "Remove")
                }
            }
        }
    }
}

@Composable
private fun EqualizerTab(state: MetrowaveUiState, vm: MetrowaveViewModel) {
    var autoEqQuery by remember { mutableStateOf("") }
    LazyColumn(
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(16.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        item(key = "eq_toggle") {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Text("Hardware Parametric EQ", style = MaterialTheme.typography.titleMedium, modifier = Modifier.weight(1f))
                Switch(
                    checked = state.settings.equalizerEnabled,
                    onCheckedChange = { vm.updateSetting("equalizerEnabled", "bool", it.toString()) },
                )
            }
        }
        item(key = "eq_presets") {
            Text("Presets", style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.onSurfaceVariant)
            LazyRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                items(state.eqCatalog.presets, key = { it.id }) { prof ->
                    FilterChip(
                        selected = state.settings.equalizerProfileJson.contains("\"id\":\"${prof.id}\""),
                        onClick = { vm.selectEqPreset(prof) },
                        label = { Text(prof.name) },
                    )
                }
            }
        }
        item(key = "eq_tempo") {
            Text("Playback Speed: ${"%.2fx".format(state.speed)}", style = MaterialTheme.typography.bodyMedium)
            Slider(value = state.speed, onValueChange = { vm.setTempo(it, state.pitch) }, valueRange = 0.5f..2.0f)
            Text("Pitch: ${"%.2fx".format(state.pitch)}", style = MaterialTheme.typography.bodyMedium)
            Slider(value = state.pitch, onValueChange = { vm.setTempo(state.speed, it) }, valueRange = 0.5f..1.5f)
            TextButton(onClick = { vm.setTempo(1.0f, 1.0f) }) { Text("Reset speed & pitch") }
        }
        item(key = "autoeq_hdr") {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Text("AutoEq Headphone Database", style = MaterialTheme.typography.titleMedium, modifier = Modifier.weight(1f))
                Button(onClick = { vm.loadAutoEqIndex() }) { Text("Load Index") }
            }
            if (state.autoEqIndex.isNotEmpty()) {
                OutlinedTextField(
                    value = autoEqQuery,
                    onValueChange = { autoEqQuery = it },
                    label = { Text("Filter headphones (e.g. Sony WH-1000XM5)") },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth(),
                )
            }
        }
        val filteredAutoEq = if (autoEqQuery.isBlank()) state.autoEqIndex.take(25)
        else state.autoEqIndex.filter { it.name.contains(autoEqQuery, ignoreCase = true) }.take(40)
        items(filteredAutoEq, key = { it.path }) { entry ->
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .clickable { vm.applyAutoEqEntry(entry) }
                    .padding(vertical = 8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Column(Modifier.weight(1f)) {
                    Text(entry.name, style = MaterialTheme.typography.bodyLarge)
                    Text("${entry.source} • ${entry.rig}", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            }
        }
    }
}
