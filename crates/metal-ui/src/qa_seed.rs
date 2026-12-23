use chrono::{Duration, Utc};
use metal_core::library::FsLibraryStore;
use metal_core::models::{AudioTrack, ClipMetadata, SessionEvent};
use metal_core::traits::LibraryStore;
use std::path::Path;

/// Seeds a deterministic set of 6 sample clips (5 clips + 1 session) with `.meta.json` sidecars
/// and 640x360 dark-styled placeholder `.thumb.jpg` images for automated visual QA.
pub fn seed_qa_clips(dir: &Path) -> Result<Vec<ClipMetadata>, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let store = FsLibraryStore::new(dir.to_path_buf());

    let specs = [
        ("VALORANT", "Ascent 1v4 Clutch", 120.0, 54_100_000u64, false, [36u8, 62, 74]),
        ("Apex Legends", "Final Ring Wipe", 78.0, 31_800_000, false, [74, 42, 36]),
        ("League of Legends", "Baron Steal Pentakill", 45.0, 18_200_000, false, [42, 54, 82]),
        ("Elden Ring", "Malenia Full Session", 2538.0, 1_840_000_000, true, [76, 62, 34]),
        ("Counter-Strike 2", "Mirage AWP Ace", 114.0, 48_200_000, false, [46, 52, 62]),
        ("Sekiro", "Isshin No-Hit Phase 3", 32.0, 12_400_000, false, [38, 66, 52]),
    ];

    let mut created = Vec::new();
    for (idx, (game, title, dur, size_bytes, is_session, accent)) in specs.into_iter().enumerate() {
        let game_dir = dir.join(game);
        std::fs::create_dir_all(&game_dir).map_err(|e| e.to_string())?;
        let mp4 = game_dir.join(format!("qa_clip_{}.mp4", idx + 1));
        if !mp4.exists() {
            std::fs::write(&mp4, b"QA_PLACEHOLDER_MP4").map_err(|e| e.to_string())?;
        }
        let thumb = FsLibraryStore::thumbnail_path_for(&mp4);
        if !thumb.exists() {
            write_placeholder_thumb(&thumb, accent)?;
        }

        let clip = ClipMetadata {
            id: format!("qa-clip-{}", idx + 1),
            title: title.to_string(),
            game: game.to_string(),
            created_at: Utc::now() - Duration::hours((idx as i64) * 3),
            duration_secs: dur,
            width: 1920,
            height: 1080,
            fps: 60,
            size_bytes,
            file_path: mp4,
            thumbnail_path: Some(thumb),
            is_full_recording: is_session,
            tracks: AudioTrack::from_names(&["Full Mix", "Game Audio", "Voice Chat", "Microphone"]),
            events: [0.25, 0.7]
                .map(|at| SessionEvent {
                    at_ms: (dur * at * 1000.0) as u64,
                    kind: "bookmark".into(),
                    source: "hotkey".into(),
                    label: String::new(),
                })
                .into(),
            made_by_us: true,
            favorite: idx == 2,
            tags: if idx == 2 { vec!["clutch".into(), "ranked".into()] } else { vec![] },
            note: if idx == 2 { "Smite at 900 health. Send to Ana.".into() } else { String::new() },
            made_from: Vec::new(),
        };
        store.save_sidecar(&clip).map_err(|e| e.to_string())?;
        created.push(clip);
    }

    Ok(created)
}

fn write_placeholder_thumb(path: &Path, accent: [u8; 3]) -> Result<(), String> {
    let w = 320u32;
    let h = 180u32;
    let mut rgb = vec![0u8; (w * h * 3) as usize];
    for y in 0..h {
        let t = y as f32 / h as f32;
        for x in 0..w {
            let s = x as f32 / w as f32;
            let idx = ((y * w + x) * 3) as usize;
            rgb[idx] = ((accent[0] as f32) * (0.4 + 0.6 * s) * (1.0 - 0.35 * t)) as u8;
            rgb[idx + 1] = ((accent[1] as f32) * (0.4 + 0.6 * s) * (1.0 - 0.35 * t)) as u8;
            rgb[idx + 2] = ((accent[2] as f32) * (0.4 + 0.6 * s) * (1.0 - 0.35 * t)) as u8;
        }
    }
    image::save_buffer(path, &rgb, w, h, image::ColorType::Rgb8).map_err(|e| e.to_string())
}
