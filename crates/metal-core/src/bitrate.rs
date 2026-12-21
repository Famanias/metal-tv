/// Computes target video bitrate in kbps to fit within `target_mb` for `duration_secs`,
/// reserving `audio_kbps` for audio and a 2% container overhead margin.
/// Returns `None` if `duration_secs <= 0.0` or `target_mb <= 0.0`.
pub fn compute_target_bitrate_kbps(
    duration_secs: f64,
    target_mb: f64,
    audio_kbps: u32,
) -> Option<u32> {
    if duration_secs <= 0.0 || target_mb <= 0.0 {
        return None;
    }
    let usable_bytes = target_mb * 1024.0 * 1024.0 * 0.98;
    let total_kbps = (usable_bytes * 8.0) / (duration_secs * 1000.0);
    let video_kbps = (total_kbps - f64::from(audio_kbps)).floor();
    let clamped = video_kbps.clamp(150.0, 50_000.0) as u32;
    Some(clamped)
}

/// Estimates output file size in megabytes for a given duration, video bitrate, and audio bitrate.
pub fn estimate_size_mb(duration_secs: f64, video_kbps: u32, audio_kbps: u32) -> f64 {
    if duration_secs <= 0.0 {
        return 0.0;
    }
    let total_bits = duration_secs * f64::from(video_kbps + audio_kbps) * 1000.0;
    let bytes_with_overhead = (total_bits / 8.0) * 1.02;
    bytes_with_overhead / (1024.0 * 1024.0)
}
