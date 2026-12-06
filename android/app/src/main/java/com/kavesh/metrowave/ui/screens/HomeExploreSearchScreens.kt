package com.kavesh.metrowave.ui.screens

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.History
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material.icons.filled.Search
import androidx.compose.material.icons.filled.Shuffle
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.kavesh.metrowave.model.BrowsePageData
import com.kavesh.metrowave.model.SongItem
import com.kavesh.metrowave.model.YTItem
import com.kavesh.metrowave.ui.components.ArtworkThumb
import com.kavesh.metrowave.ui.components.MediaCarouselSection
import com.kavesh.metrowave.ui.components.SongRow
import com.kavesh.metrowave.viewmodel.MetrowaveUiState
import com.kavesh.metrowave.viewmodel.MetrowaveViewModel
import com.kavesh.metrowave.viewmodel.NavDest

@Composable
fun HomeScreen(
    state: MetrowaveUiState,
    vm: MetrowaveViewModel,
    onAddToPlaylist: (SongItem) -> Unit,
) {
    val page = state.homePage
    LazyColumn(
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(bottom = 110.dp),
    ) {
        item(key = "home_header") {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 16.dp, vertical = 10.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    text = "Home",
                    style = MaterialTheme.typography.headlineSmall,
                    fontWeight = FontWeight.Bold,
                    modifier = Modifier.weight(1f),
                )
                IconButton(onClick = { vm.loadHome() }) {
                    Icon(Icons.Default.Refresh, contentDescription = "Refresh Home")
                }
            }
        }

        if (page != null && page.chips.isNotEmpty()) {
            item(key = "home_chips") {
                LazyRow(
                    contentPadding = PaddingValues(horizontal = 16.dp, vertical = 4.dp),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    items(page.chips, key = { "${it.title}_${it.params}" }) { chip ->
                        val selected = state.selectedHomeChip == chip.title
                        FilterChip(
                            selected = selected,
                            onClick = {
                                if (selected) vm.loadHome(null, null, "")
                                else vm.loadHome(null, chip.params, chip.title)
                            },
                            label = { Text(chip.title) },
                        )
                    }
                }
            }
        }

        if (state.homeLoading && page == null) {
            item(key = "home_loading") {
                Box(Modifier.fillMaxWidth().padding(48.dp), contentAlignment = Alignment.Center) {
                    CircularProgressIndicator()
                }
            }
        } else if (state.homeError != null && page == null) {
            item(key = "home_err") {
                Column(Modifier.padding(20.dp)) {
                    Text(
                        text = "Home load error: ${state.homeError}",
                        color = MaterialTheme.colorScheme.error,
                    )
                    Spacer(Modifier.height(8.dp))
                    Button(onClick = { vm.loadHome() }) { Text("Retry") }
                }
            }
        }

        if (page != null) {
            items(
                items = page.sections,
                key = { "${it.title}_${it.browseId}_${it.items.size}" },
            ) { sec ->
                val sectionSongs = sec.items.filterIsInstance<YTItem.Song>().map { it.toSongItem() }
                MediaCarouselSection(
                    title = sec.title,
                    items = sec.items,
                    onItemClick = { vm.openItem(it, sectionSongs) },
                    onMoreClick = sec.browseId?.let { bid ->
                        { vm.navigate(NavDest.Browse(bid, sec.title, sec.params)) }
                    },
                )
            }
            if (page.continuation != null) {
                item(key = "home_more") {
                    Box(Modifier.fillMaxWidth().padding(16.dp), contentAlignment = Alignment.Center) {
                        OutlinedButton(onClick = { vm.loadHome(continuation = page.continuation) }) {
                            Text("Load more recommendations")
                        }
                    }
                }
            }
        }
    }
}

@Composable
fun BrowseSectionListScreen(
    title: String,
    page: BrowsePageData?,
    loading: Boolean,
    error: String?,
    vm: MetrowaveViewModel,
    onRefresh: () -> Unit,
    onLoadMore: ((String) -> Unit)? = null,
    onAddToPlaylist: (SongItem) -> Unit,
) {
    val activeSongId = vm.currentSong()?.id
    LazyColumn(
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(bottom = 110.dp),
    ) {
        item(key = "browse_hdr") {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 16.dp, vertical = 10.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    text = page?.title ?: title,
                    style = MaterialTheme.typography.headlineSmall,
                    fontWeight = FontWeight.Bold,
                    modifier = Modifier.weight(1f),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                IconButton(onClick = onRefresh) {
                    Icon(Icons.Default.Refresh, contentDescription = "Refresh")
                }
            }
        }
        if (loading && page == null) {
            item(key = "browse_loading") {
                Box(Modifier.fillMaxWidth().padding(48.dp), contentAlignment = Alignment.Center) {
                    CircularProgressIndicator()
                }
            }
        } else if (error != null && page == null) {
            item(key = "browse_error") {
                Column(Modifier.padding(20.dp)) {
                    Text(error, color = MaterialTheme.colorScheme.error)
                    Spacer(Modifier.height(8.dp))
                    Button(onClick = onRefresh) { Text("Retry") }
                }
            }
        }
        if (page != null) {
            items(page.sections, key = { "${it.title}_${it.items.size}" }) { sec ->
                val songs = sec.items.filterIsInstance<YTItem.Song>().map { it.toSongItem() }
                if (songs.size == sec.items.size && songs.isNotEmpty() && sec.items.size <= 16) {
                    Column {
                        Text(
                            text = sec.title,
                            style = MaterialTheme.typography.titleMedium,
                            fontWeight = FontWeight.SemiBold,
                            modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
                        )
                        songs.forEachIndexed { idx, song ->
                            SongRow(
                                song = song,
                                isPlaying = song.id == activeSongId,
                                isLiked = false,
                                onClick = { vm.playSongList(songs, idx, sec.title) },
                                onToggleLike = { vm.toggleLike(song) },
                                onEnqueueNext = { vm.enqueueNext(listOf(song)) },
                                onEnqueueEnd = { vm.enqueueEnd(listOf(song)) },
                                onToggleLibrary = { vm.toggleLibrary(song) },
                                onDownload = { vm.downloadSong(song) },
                                onAddToPlaylist = { onAddToPlaylist(song) },
                            )
                        }
                    }
                } else {
                    MediaCarouselSection(
                        title = sec.title,
                        items = sec.items,
                        onItemClick = { vm.openItem(it, songs) },
                        onMoreClick = sec.browseId?.let { bid ->
                            { vm.navigate(NavDest.Browse(bid, sec.title, sec.params)) }
                        },
                    )
                }
            }
            val cont = page.continuation
            if (cont != null && onLoadMore != null) {
                item(key = "browse_cont") {
                    Box(Modifier.fillMaxWidth().padding(16.dp), contentAlignment = Alignment.Center) {
                        OutlinedButton(onClick = { onLoadMore(cont) }) { Text("Load more") }
                    }
                }
            }
        }
    }
}

@Composable
fun SearchScreen(
    state: MetrowaveUiState,
    vm: MetrowaveViewModel,
    onAddToPlaylist: (SongItem) -> Unit,
) {
    val activeSongId = vm.currentSong()?.id
    val filters = listOf<Pair<String?, String>>(
        null to "All",
        "songs" to "Songs",
        "videos" to "Videos",
        "albums" to "Albums",
        "artists" to "Artists",
        "featured_playlist" to "Featured Playlists",
        "playlists" to "Playlists",
        "podcasts" to "Podcasts",
        "episodes" to "Episodes",
    )

    Column(modifier = Modifier.fillMaxSize()) {
        OutlinedTextField(
            value = state.searchQuery,
            onValueChange = { vm.onSearchInputChanged(it) },
            placeholder = { Text("Search songs, artists, albums...") },
            leadingIcon = { Icon(Icons.Default.Search, contentDescription = null) },
            trailingIcon = {
                if (state.searchQuery.isNotEmpty()) {
                    IconButton(onClick = { vm.onSearchInputChanged("") }) {
                        Icon(Icons.Default.Close, contentDescription = "Clear")
                    }
                }
            },
            singleLine = true,
            shape = RoundedCornerShape(24.dp),
            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
            keyboardActions = KeyboardActions(onSearch = { vm.submitSearch() }),
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 16.dp, vertical = 8.dp),
        )

        LazyRow(
            contentPadding = PaddingValues(horizontal = 16.dp, vertical = 4.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            items(filters, key = { it.second }) { (key, label) ->
                FilterChip(
                    selected = state.searchFilter == key,
                    onClick = { vm.setSearchFilter(key) },
                    label = { Text(label) },
                )
            }
        }

        LazyColumn(
            modifier = Modifier.fillMaxSize(),
            contentPadding = PaddingValues(bottom = 110.dp),
        ) {
            if (state.searchLoading) {
                item(key = "s_load") {
                    Box(Modifier.fillMaxWidth().padding(40.dp), contentAlignment = Alignment.Center) {
                        CircularProgressIndicator()
                    }
                }
            } else if (state.searchQuery.isBlank() || (state.searchSummary == null && state.searchFiltered == null)) {
                val sug = state.suggestions
                if (sug != null) {
                    items(sug.history, key = { "h_$it" }) { hist ->
                        Row(
                            modifier = Modifier
                                .fillMaxWidth()
                                .clickable { vm.submitSearch(hist) }
                                .padding(horizontal = 16.dp, vertical = 10.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Icon(Icons.Default.History, contentDescription = null, tint = MaterialTheme.colorScheme.onSurfaceVariant)
                            Spacer(Modifier.width(12.dp))
                            Text(hist, modifier = Modifier.weight(1f))
                            IconButton(onClick = { vm.deleteSearchHistory(hist) }) {
                                Icon(Icons.Default.Close, contentDescription = "Remove")
                            }
                        }
                    }
                    items(sug.queries, key = { "q_$it" }) { q ->
                        Row(
                            modifier = Modifier
                                .fillMaxWidth()
                                .clickable { vm.submitSearch(q) }
                                .padding(horizontal = 16.dp, vertical = 12.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Icon(Icons.Default.Search, contentDescription = null, tint = MaterialTheme.colorScheme.onSurfaceVariant)
                            Spacer(Modifier.width(12.dp))
                            Text(q)
                        }
                    }
                }
            } else if (state.searchFiltered != null) {
                state.searchFiltered.sections.forEach { sec ->
                    item(key = "sf_hdr_${sec.title}") {
                        Text(
                            text = sec.title,
                            style = MaterialTheme.typography.titleMedium,
                            fontWeight = FontWeight.SemiBold,
                            modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
                        )
                    }
                    val songs = sec.items.filterIsInstance<YTItem.Song>().map { it.toSongItem() }
                    itemsIndexed(sec.items, key = { i, it -> "${it.itemId}_$i" }) { _, it ->
                        SearchYTItemRow(
                            item = it,
                            isPlaying = it.itemId == activeSongId,
                            isLiked = state.likedIds.contains(it.itemId),
                            onClick = { vm.openItem(it, songs) },
                            vm = vm,
                            onAddToPlaylist = onAddToPlaylist,
                        )
                    }
                }
            } else if (state.searchSummary != null) {
                if (state.searchSummary.onlineSearchFailed) {
                    item(key = "offline_warn") {
                        Text(
                            text = "Online search failed. Showing saved library matches if available.",
                            color = MaterialTheme.colorScheme.error,
                            modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
                        )
                    }
                }
                state.searchSummary.summaries.forEach { group ->
                    item(key = "ss_${group.title}") {
                        Text(
                            text = group.title,
                            style = MaterialTheme.typography.titleMedium,
                            fontWeight = FontWeight.SemiBold,
                            modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
                        )
                    }
                    val songs = group.items.filterIsInstance<YTItem.Song>().map { it.toSongItem() }
                    itemsIndexed(group.items, key = { i, it -> "${group.title}_${it.itemId}_$i" }) { _, it ->
                        SearchYTItemRow(
                            item = it,
                            isPlaying = it.itemId == activeSongId,
                            isLiked = state.likedIds.contains(it.itemId),
                            onClick = { vm.openItem(it, songs) },
                            vm = vm,
                            onAddToPlaylist = onAddToPlaylist,
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun SearchYTItemRow(
    item: YTItem,
    isPlaying: Boolean,
    isLiked: Boolean,
    onClick: () -> Unit,
    vm: MetrowaveViewModel,
    onAddToPlaylist: (SongItem) -> Unit,
) {
    if (item is YTItem.Song) {
        val song = item.toSongItem()
        SongRow(
            song = song,
            isPlaying = isPlaying,
            isLiked = isLiked,
            onClick = onClick,
            onToggleLike = { vm.toggleLike(song) },
            onEnqueueNext = { vm.enqueueNext(listOf(song)) },
            onEnqueueEnd = { vm.enqueueEnd(listOf(song)) },
            onToggleLibrary = { vm.toggleLibrary(song) },
            onDownload = { vm.downloadSong(song) },
            onAddToPlaylist = { onAddToPlaylist(song) },
        )
    } else {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .clickable(onClick = onClick)
                .padding(horizontal = 16.dp, vertical = 10.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            ArtworkThumb(
                url = item.itemThumb,
                contentDescription = item.itemTitle,
                circular = item is YTItem.Artist,
                modifier = Modifier.size(50.dp),
            )
            Spacer(Modifier.width(12.dp))
            Column(Modifier.weight(1f)) {
                Text(item.itemTitle, style = MaterialTheme.typography.bodyLarge, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text(
                    item.itemSubtitle,
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
}

@Composable
fun SongCollectionDetailScreen(
    title: String,
    subtitle: String?,
    artworkUrl: String?,
    songs: List<SongItem>,
    loading: Boolean,
    vm: MetrowaveViewModel,
    state: MetrowaveUiState,
    onAddToPlaylist: (SongItem) -> Unit,
) {
    val activeSongId = vm.currentSong()?.id
    LazyColumn(
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(bottom = 110.dp),
    ) {
        item(key = "detail_hdr") {
            Column(
                modifier = Modifier.fillMaxWidth().padding(20.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                ArtworkThumb(url = artworkUrl, contentDescription = title, modifier = Modifier.size(180.dp))
                Spacer(Modifier.height(14.dp))
                Text(title, style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.Bold)
                if (!subtitle.isNullOrBlank()) {
                    Text(subtitle, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                Spacer(Modifier.height(14.dp))
                Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    Button(
                        enabled = songs.isNotEmpty(),
                        onClick = { vm.playSongList(songs, 0, title) },
                    ) {
                        Icon(Icons.Default.PlayArrow, contentDescription = null)
                        Spacer(Modifier.width(6.dp))
                        Text("Play")
                    }
                    OutlinedButton(
                        enabled = songs.isNotEmpty(),
                        onClick = {
                            vm.playSongList(songs.shuffled(), 0, title)
                        },
                    ) {
                        Icon(Icons.Default.Shuffle, contentDescription = null)
                        Spacer(Modifier.width(6.dp))
                        Text("Shuffle")
                    }
                }
            }
        }
        if (loading && songs.isEmpty()) {
            item(key = "detail_load") {
                Box(Modifier.fillMaxWidth().padding(32.dp), contentAlignment = Alignment.Center) {
                    CircularProgressIndicator()
                }
            }
        }
        itemsIndexed(songs, key = { i, s -> "${s.id}_$i" }) { idx, song ->
            SongRow(
                song = song,
                isPlaying = song.id == activeSongId,
                isLiked = state.likedIds.contains(song.id),
                isDownloading = state.downloadingIds.contains(song.id),
                onClick = { vm.playSongList(songs, idx, title) },
                onToggleLike = { vm.toggleLike(song) },
                onEnqueueNext = { vm.enqueueNext(listOf(song)) },
                onEnqueueEnd = { vm.enqueueEnd(listOf(song)) },
                onToggleLibrary = { vm.toggleLibrary(song) },
                onDownload = { vm.downloadSong(song) },
                onAddToPlaylist = { onAddToPlaylist(song) },
            )
        }
    }
}
