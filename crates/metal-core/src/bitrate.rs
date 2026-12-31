/// Estimates output file size in megabytes for a given duration, video bitrate, and audio bitrate.
pub fn estimate_size_mb(duration_secs: f64, video_kbps: u32, audio_kbps: u32) -> f64 {
    if duration_secs <= 0.0 {
        return 0.0;
    }
    let total_bits = duration_secs * f64::from(video_kbps + audio_kbps) * 1000.0;
    let bytes_with_overhead = (total_bits / 8.0) * 1.02;
    bytes_with_overhead / (1024.0 * 1024.0)
}
