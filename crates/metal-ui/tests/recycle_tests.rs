use metal_ui::recycle::{bin_capacity, recycle};
use std::os::windows::fs::OpenOptionsExt;

/// Uses the real Recycle Bin, and takes its own file out again.
#[test]
fn a_recycled_file_is_whole_and_can_be_restored() {
    let dir = tempfile::tempdir().unwrap();
    let video = dir.path().join("1v5, ace é.mp4");
    std::fs::write(&video, b"clip").unwrap();

    assert!(bin_capacity(&video).unwrap() > 0);
    // Held open by another program: nothing happens, and the caller can tell why.
    let held = std::fs::File::options().read(true).share_mode(1).open(&video).unwrap();
    assert_eq!(recycle(&video).unwrap_err().raw_os_error(), Some(32));
    drop(held);
    assert!(video.exists());

    let in_bin = recycle(&video).unwrap();
    assert!(!video.exists());
    // Older drives have it in capitals.
    let place = in_bin.to_string_lossy().to_lowercase();
    assert!(place.contains("$recycle.bin"), "{in_bin:?}");
    assert_eq!(std::fs::read(&in_bin).unwrap(), b"clip");

    // `$R…` is the file, `$I…` the note of where it came from.
    let name = in_bin.file_name().unwrap().to_string_lossy().replacen("$R", "$I", 1);
    std::fs::remove_file(in_bin.with_file_name(name)).unwrap();
    std::fs::remove_file(&in_bin).unwrap();
}
