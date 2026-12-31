package io.github.famanias.metaltv

/** [Library] is only for a new video, and [Link] only for a clip that's in there already. */
enum class ShareTo { Phone, Library, TikTok, YouTube, Discord, Link, MoreApps }

/** [short] is the picture's shorter side. */
data class Quality(val short: Int = 1080, val fps: Int = 30) {
    override fun toString() = "${short}p • $fps fps"
}

/** [what] is "Downloading", "Making the video" or "Uploading". Without a [fraction] it isn't known how far it is. */
data class Work(val what: String, val fraction: Float? = null)

data class ShareState(
    val quality: Quality = Quality(),
    val qualities: List<Quality> = listOf(Quality()),
    /** The others aren't shown, such as TikTok where it isn't installed. */
    val available: Set<ShareTo> = ShareTo.entries.toSet(),
    val work: Work? = null,
    /** How it went: "Saved to your gallery." */
    val message: String? = null,
    /** Why it didn't work: a whole sentence for the user. */
    val problem: String? = null,
    /** Anyone with the link can watch right now. */
    val linkOn: Boolean = false,
    /** Discord was chosen, but its webhook address isn't known yet. */
    val asksWebhook: Boolean = false,
)
