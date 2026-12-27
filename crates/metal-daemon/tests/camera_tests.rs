use metal_daemon::camera::{list_cameras, open_camera, open_video, rank_formats, CameraFormat};
use metal_ffmpeg::discovery::discover_ffmpeg;
use tempfile::tempdir;

fn best(formats: &[(u32, u32, f64)]) -> Option<(u32, u32, f64)> {
    let list: Vec<CameraFormat> = formats
        .iter()
        .map(|&(width, height, fps)| CameraFormat { width, height, fps })
        .collect();
    rank_formats(&list).first().map(|&i| formats[i])
}

#[test]
fn picks_a_small_smooth_widescreen_format() {
    let full = [
        (3840, 2160, 30.0),
        (1920, 1080, 30.0),
        (1280, 720, 10.0),
        (1280, 720, 60.0),
        (1280, 720, 29.97),
        (640, 480, 30.0),
    ];
    assert_eq!(best(&full), Some((1280, 720, 29.97)), "widescreen, like the box in Settings");
    assert_eq!(best(&[full[4], (640, 360, 30.0), full[5]]), Some((640, 360, 30.0)));
    // Smooth and smaller wins over large and slow.
    assert_eq!(best(&[(1280, 720, 10.0), (640, 480, 25.0)]), Some((640, 480, 25.0)));
    assert_eq!(best(&[(1920, 1080, 30.0), (640, 480, 15.0)]), Some((640, 480, 15.0)));
    assert_eq!(best(&[(2560, 1440, 30.0), (1920, 1080, 30.0)]), Some((1920, 1080, 30.0)));
    assert_eq!(best(&[(3840, 2160, 30.0), (0, 0, 30.0), (u32::MAX, 720, 30.0)]), None);
}

/// Red above blue, read through the same code as a camera.
fn check_video(name: &str, width: u32, height: u32, codec: &[&str]) {
    let dir = tempdir().unwrap();
    let path = dir.path().join(name);
    let half = height / 2;
    let video = format!(
        "color=red:s={width}x{half}:r=30:d=0.2[a];color=blue:s={width}x{half}:r=30:d=0.2[b];[a][b]vstack"
    );
    let made = std::process::Command::new(discover_ffmpeg().expect("ffmpeg.exe required").ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i", &video])
        .args(codec)
        .arg(&path)
        .status()
        .unwrap();
    assert!(made.success());

    let mut camera = open_video(&path).unwrap();
    let mut pictures = 0;
    let why = loop {
        let picture = match camera.next_picture() {
            Ok(picture) => picture,
            Err(why) => break why,
        };
        pictures += 1;
        assert_eq!((picture.width, picture.height), (width, height), "{name}");
        assert_eq!(picture.bgra.len(), (width * height * 4) as usize);
        for x in [0, width / 2, width - 1] {
            for (y, [b, g, r]) in [(0, [0u8, 0, 255]), (height - 1, [255, 0, 0])] {
                let at = ((y * width + x) * 4) as usize;
                let seen = &picture.bgra[at..at + 4];
                let near = seen.iter().zip([b, g, r, 255]).all(|(a, b)| a.abs_diff(b) < 40);
                assert!(near && seen[3] == 255, "{name}: {seen:?} at {x},{y}");
            }
        }
    };
    assert!(pictures >= 4, "{name}: {pictures} pictures");
    assert_eq!(why, "The camera stopped");
}

#[test]
fn reads_every_kind_of_picture_the_right_way_up() {
    check_video("mjpg.avi", 640, 360, &["-c:v", "mjpeg", "-pix_fmt", "yuvj422p"]);
    check_video("yuy2.avi", 640, 360, &["-c:v", "rawvideo", "-pix_fmt", "yuyv422"]);
    check_video("nv12.avi", 640, 360, &["-c:v", "rawvideo", "-pix_fmt", "nv12"]);
    // Codecs round these sizes up.
    check_video("padded.avi", 326, 244, &["-c:v", "mjpeg", "-pix_fmt", "yuvj422p"]);
    check_video("padded.mp4", 326, 244, &["-c:v", "libx264", "-pix_fmt", "yuv420p"]);
}

#[test]
fn lists_cameras_and_never_swaps_a_missing_one() {
    for camera in list_cameras() {
        assert!(!camera.id.is_empty() && !camera.name.is_empty());
    }
    let missing = open_camera(Some("not a camera")).err();
    assert_eq!(missing.as_deref(), Some("Camera is unplugged"));
}
