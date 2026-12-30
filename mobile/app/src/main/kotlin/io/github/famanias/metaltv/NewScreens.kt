package io.github.famanias.metaltv

import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.ImageBitmap
import java.io.File

// The screens to come: what each one shows and asks for. Their looks follow in the next pull request.

@Composable
private fun Unbuilt(title: String, onBack: () -> Unit) = Page(title, onBack) { Text("Not built yet.", style = Metal.Small) }

/** [knownTags] are offered while typing a new one. */
@Composable
fun DetailsScreen(
    clip: Clip, picture: File?, knownTags: List<String>, onBack: () -> Unit,
    onSave: (title: String, tags: List<String>, note: String, favorite: Boolean) -> Unit,
) = Unbuilt("Edit details", onBack)

/** A new album, or with a [name] the one to change. [picked] are [Clip.id]s. [taken] are the names of the other albums. */
@Composable
fun AlbumScreen(
    name: String?, picked: Set<String>, clips: List<Clip>, picture: (Clip) -> File?, taken: List<String>, onBack: () -> Unit,
    onSave: (name: String, picked: Set<String>) -> Unit,
) = Unbuilt(if (name == null) "New album" else "Edit album", onBack)

/** The game can be one of [games] or typed. [notice] is a whole sentence, such as that uploads wait for Wi-Fi. */
@Composable
fun ImportScreen(
    items: List<ImportItem>, games: List<String>, knownTags: List<String>, onChange: (ImportItem) -> Unit, onRemove: (id: String) -> Unit,
    onImport: () -> Unit, onBack: () -> Unit, notice: String? = null,
) = Unbuilt("Import videos", onBack)

@Composable
fun ShareSheet(
    state: ShareState, onQuality: (Quality) -> Unit, onShare: (ShareTo) -> Unit, onCancel: () -> Unit, onWebhook: (String) -> Unit,
    onTurnOffLink: () -> Unit, onClose: () -> Unit,
) = Sheet("Share clip", onClose) { Text("Not built yet.", style = Metal.Small) }

/** [icon] is asked for once for each game on the screen. */
@Composable
fun RecordScreen(
    state: RecorderState, icon: suspend (Game) -> ImageBitmap?, onOptions: (RecordOptions) -> Unit, onPlay: (Game) -> Unit,
    onStart: () -> Unit, onStop: () -> Unit, onBack: () -> Unit,
) = Unbuilt("Record a game", onBack)

/** [video] fills the room it gets with the picture at the playhead. */
@Composable
fun EditorScreen(state: EditorState, actions: EditorActions, video: @Composable () -> Unit) = Unbuilt("Edit clip", actions::close)

@Composable
fun JoinScreen(
    items: List<JoinItem>, picture: (Clip) -> File?, onMove: (from: Int, to: Int) -> Unit, onRemove: (id: String) -> Unit,
    onAdd: () -> Unit, onContinue: () -> Unit, onClose: () -> Unit,
) = Unbuilt("Join clips", onClose)

@Composable
fun MontageScreen(
    state: MontageState, picture: (Clip) -> File?, onGame: (String?) -> Unit, onAlbum: (String?) -> Unit, onPeriod: (Period) -> Unit,
    onSeconds: (Int) -> Unit, onMake: () -> Unit, onBack: () -> Unit,
) = Unbuilt("Auto montage", onBack)

/** The numbers, and all [clips] by date on the other tab. [clips] are of the chosen game only, newest first. */
@Composable
fun StatsScreen(
    state: StatsState, clips: List<Clip>, picture: (Clip) -> File?, onGame: (String?) -> Unit, onBy: (StatsBy) -> Unit,
    onOpen: (Clip) -> Unit, onBack: () -> Unit,
) = Unbuilt("Stats", onBack)
