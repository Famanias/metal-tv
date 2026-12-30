package io.github.famanias.metaltv

import android.graphics.Bitmap

/** A video picked from the gallery, before it's uploaded. */
data class ImportItem(
    val id: String,
    val picture: Bitmap?,
    val durationSecs: Double,
    val sizeBytes: Long,
    val title: String,
    val game: String = "",
    val tags: List<String> = emptyList(),
)

/** A video on its way to Drive, as the library shows it. */
data class Upload(val id: String, val title: String, val game: String, val state: UploadState)

sealed interface UploadState {
    /** [why] is what it waits for, such as "Waiting for Wi-Fi". */
    data class Waiting(val why: String) : UploadState

    /** [fraction] is from 0 to 1. */
    data class Running(val fraction: Float) : UploadState

    /** [why] is a whole sentence for the user. */
    data class Failed(val why: String) : UploadState
}
