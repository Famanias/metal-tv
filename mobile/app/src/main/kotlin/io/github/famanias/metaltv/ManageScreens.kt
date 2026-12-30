package io.github.famanias.metaltv

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import java.io.File

private const val TITLE_LIMIT = 200
private const val NOTE_LIMIT = 10_000

/** Leaves at once if nothing [changed], and asks first otherwise. The answer is what a back button calls. */
@Composable
fun askBeforeLeaving(changed: Boolean, onLeave: () -> Unit): () -> Unit {
    var asking by rememberSaveable { mutableStateOf(false) }
    BackHandler(changed) { asking = true }
    if (asking) Question("Discard your changes?", "What you changed here isn't saved.", "Discard", onLeave) { asking = false }
    return { if (changed) asking = true else onLeave() }
}

/** [knownTags] are offered while typing a new one. */
@Composable
fun DetailsScreen(
    clip: Clip, picture: File?, knownTags: List<String>, onBack: () -> Unit,
    onSave: (title: String, tags: List<String>, note: String, favorite: Boolean) -> Unit,
) {
    val before = clip.details
    // The name the user sees: a title that the PC made up from the file name isn't one to edit.
    val name = clip.heading
    var title by rememberSaveable { mutableStateOf(name) }
    var tags by rememberSaveable { mutableStateOf(clip.tags) }
    var note by rememberSaveable { mutableStateOf(before?.note.orEmpty()) }
    var favorite by rememberSaveable { mutableStateOf(clip.favorite) }
    val changed = title.trim() != name || tags != clip.tags || note != before?.note.orEmpty() || favorite != clip.favorite
    val leave = askBeforeLeaving(changed, onBack)

    Page("Edit details", leave, bottom = {
        MetalButton("Save", Modifier.fillMaxWidth(), main = true, enabled = title.isNotBlank()) {
            // An untouched made-up title stays what it was.
            onSave(if (title.trim() == name) before?.title ?: name else title.trim(), tags, note.trim(), favorite)
        }
    }) {
        Row(horizontalArrangement = Arrangement.spacedBy(17.dp), verticalAlignment = Alignment.CenterVertically) {
            Thumb(picture, with(LocalDensity.current) { 181.dp.roundToPx() }, Modifier.weight(1f, fill = false).width(181.dp))
            Column(Modifier.weight(1f), Arrangement.spacedBy(4.dp)) {
                if (clip.game.isNotEmpty()) Text(clip.game, style = Metal.Body.copy(color = Metal.TextSecondary))
                Text(formatWhen(clip.createdAt), style = Metal.Body.copy(color = Metal.TextSecondary))
            }
        }
        Labeled("Title") { Field(title, { title = it }, "Title", limit = TITLE_LIMIT) }
        Labeled("Tags") { Tags(tags, knownTags) { tags = it } }
        Labeled("Note") { Field(note, { note = it }, "Note", limit = NOTE_LIMIT, lines = 4) }
        SettingLine("Favorite", Modifier.panel().toggleable(favorite, role = Role.Switch) { favorite = it }) { Switch(favorite) }
    }
}

/** A new album, or with a [name] the one to change. [picked] are [Clip.id]s. [taken] are the names of the other albums. */
@Composable
fun AlbumScreen(
    name: String?, picked: Set<String>, clips: List<Clip>, picture: (Clip) -> File?, taken: List<String>, onBack: () -> Unit,
    onSave: (name: String, picked: Set<String>) -> Unit,
) {
    var typed by rememberSaveable { mutableStateOf(name.orEmpty()) }
    var chosen by rememberSaveable { mutableStateOf(picked.toList()) }
    val leave = askBeforeLeaving(typed.trim() != name.orEmpty() || chosen.toSet() != picked, onBack)
    // Two albums that differ only in capitals would be one.
    val exists = taken.any { it.equals(typed.trim(), ignoreCase = true) }
    val gap = 16.dp

    Column(Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal + WindowInsetsSides.Top))) {
        Header(if (name == null) "New album" else "Edit album", leave)
        BoxWithConstraints(Modifier.weight(1f)) {
            val columns = ((maxWidth - gap) / 170.dp).toInt().coerceAtLeast(2)
            val width = with(LocalDensity.current) { (maxWidth / columns).roundToPx() }
            LazyVerticalGrid(
                GridCells.Fixed(columns), Modifier.fillMaxSize(),
                contentPadding = PaddingValues(Metal.Margin, 28.dp, Metal.Margin, 18.dp),
                verticalArrangement = Arrangement.spacedBy(gap), horizontalArrangement = Arrangement.spacedBy(gap),
            ) {
                item(span = { GridItemSpan(maxLineSpan) }) {
                    Column(Modifier.padding(bottom = 12.dp), Arrangement.spacedBy(8.dp)) {
                        Label("Name")
                        Field(typed, { typed = it }, "Name", hint = "Best clutches", limit = TAG_LIMIT)
                        if (exists) Text("There's already an album with this name.", style = Metal.Small.copy(color = Metal.Text))
                    }
                }
                item(span = { GridItemSpan(maxLineSpan) }) { Label("Clips", "${chosen.size} selected") }
                items(clips, key = { it.id }) { clip ->
                    PickThumb(clip, picture(clip), width, clip.id in chosen) { on -> chosen = if (on) chosen + clip.id else chosen - clip.id }
                }
            }
        }
        Bottom {
            if (chosen.isEmpty()) Text("An album needs at least one clip.", style = Metal.Small, textAlign = TextAlign.Center)
            MetalButton(
                if (name == null) "Create Album" else "Save", Modifier.fillMaxWidth(), main = true,
                enabled = typed.isNotBlank() && chosen.isNotEmpty() && !exists,
            ) { onSave(typed.trim(), chosen.toSet()) }
        }
    }
}

/** Puts clips in an album that's there, or in a new one. */
@Composable
fun AlbumSheet(albums: List<String>, onAdd: (String) -> Unit, onNew: () -> Unit, onClose: () -> Unit) = Sheet("Add to album", onClose) {
    Column {
        SheetRow(R.drawable.ic_plus, "New album") { onClose(); onNew() }
        for (album in albums) {
            Line()
            SheetRow(R.drawable.ic_album, album) { onClose(); onAdd(album) }
        }
    }
}

@Composable
fun DeleteSheet(clips: List<Clip>, onDelete: (alsoFromPc: Boolean) -> Unit, onClose: () -> Unit) {
    // Unticked every time: it's the bigger step.
    var fromPc by remember { mutableStateOf(false) }
    val one = clips.size == 1
    val they = if (one) "It" else "They"
    val here = clips.count { it.onlyHere }
    Sheet(if (one) "Delete this clip?" else "Delete ${clips.size} clips?", onClose) {
        Text(
            when (here) {
                0 -> "$they'll be removed from Google Drive."
                clips.size -> "$they'll be removed from this phone. There's no other copy."
                else -> "They'll be removed from Google Drive. $here of them ${if (here == 1) "is" else "are"} only on this phone, with no other copy."
            },
            style = Metal.Body.copy(color = Metal.TextSecondary),
        )
        if (here < clips.size) Row(
            Modifier.fillMaxWidth().toggleable(fromPc, role = Role.Checkbox) { fromPc = it }.heightIn(min = 48.dp),
            Arrangement.spacedBy(18.dp), Alignment.CenterVertically,
        ) {
            val shape = RoundedCornerShape(4.dp)
            Box(
                Modifier.size(20.dp).background(if (fromPc) Metal.Amber else Metal.Surface, shape)
                    .border(2.dp, if (fromPc) Metal.Amber else Metal.BorderStrong, shape),
                Alignment.Center,
            ) { if (fromPc) MetalIcon(R.drawable.ic_check, null, Metal.Canvas, 16.dp) }
            Column {
                Text("Also delete from my PC", style = Metal.Body)
                Text(if (one) "The file goes to the Recycle Bin." else "The files go to the Recycle Bin.", style = Metal.Small)
            }
        }
        Row(horizontalArrangement = Arrangement.spacedBy(14.dp)) {
            MetalButton("Cancel", Modifier.weight(1f), onTap = onClose)
            MetalButton("Delete", Modifier.weight(1f), danger = true) { onClose(); onDelete(fromPc) }
        }
    }
}

/** Renames or removes a bookmark. Without a name it's called "Bookmark". */
@Composable
fun BookmarkSheet(bookmark: Moment, onRename: (String) -> Unit, onRemove: () -> Unit, onClose: () -> Unit) {
    var name by rememberSaveable { mutableStateOf(bookmark.label) }
    Sheet("Bookmark at ${formatDuration(bookmark.atMs / 1000.0)}", onClose) {
        Labeled("Name") { Field(name, { name = it }, "Name", hint = "Bookmark", limit = MAX_BOOKMARK) }
        Row(horizontalArrangement = Arrangement.spacedBy(14.dp)) {
            MetalButton("Remove", Modifier.weight(1f), R.drawable.ic_delete) { onClose(); onRemove() }
            MetalButton("Save", Modifier.weight(1f), main = true) { onClose(); onRename(name.trim()) }
        }
    }
}

/** More clips for a video made of several. */
@Composable
fun PickSheet(clips: List<Clip>, picture: (Clip) -> File?, onPick: (List<Clip>) -> Unit, onClose: () -> Unit) {
    var chosen by remember { mutableStateOf(emptyList<Clip>()) }
    val width = with(LocalDensity.current) { 190.dp.roundToPx() }
    Sheet("Add clips", onClose, scrolls = false) {
        LazyVerticalGrid(
            GridCells.Adaptive(150.dp), Modifier.weight(1f, fill = false),
            verticalArrangement = Arrangement.spacedBy(12.dp), horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            items(clips, key = { it.id }) { clip ->
                PickThumb(clip, picture(clip), width, clip in chosen) { on -> chosen = if (on) chosen + clip else chosen - clip }
            }
        }
        MetalButton(if (chosen.isEmpty()) "Add" else "Add ${chosen.size}", Modifier.fillMaxWidth(), main = true, enabled = chosen.isNotEmpty()) {
            onClose()
            onPick(chosen)
        }
    }
}
