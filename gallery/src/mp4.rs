//! Just enough MP4 reading to reject files that aren't videos and to get the picture size.

use std::io::{Error, ErrorKind, Read, Result, Seek, SeekFrom};
use std::ops::Range;

/// Far above any real clip; stops a crafted file from keeping a thread busy.
const MAX_BOXES: usize = 100_000;

fn invalid() -> Error {
    ErrorKind::InvalidData.into()
}

/// Boxes inside `range`. They must fill it exactly, so a cut-off file is rejected.
fn boxes(r: &mut (impl Read + Seek), range: Range<u64>) -> Result<Vec<([u8; 4], Range<u64>)>> {
    let mut found = Vec::new();
    let mut pos = range.start;
    while pos < range.end {
        let mut head = [0u8; 8];
        r.seek(SeekFrom::Start(pos))?;
        r.read_exact(&mut head)?;
        let kind = [head[4], head[5], head[6], head[7]];
        let (head_len, size) = match u32::from_be_bytes([head[0], head[1], head[2], head[3]]) {
            0 => (8, range.end - pos),
            1 => {
                let mut long = [0u8; 8];
                r.read_exact(&mut long)?;
                (16, u64::from_be_bytes(long))
            }
            n => (8, u64::from(n)),
        };
        if size < head_len || size > range.end - pos || found.len() == MAX_BOXES {
            return Err(invalid());
        }
        found.push((kind, pos + head_len..pos + size));
        pos += size;
    }
    Ok(found)
}

/// Width and height of the first video track. `InvalidData` or `UnexpectedEof` means "not an MP4 video".
pub fn video_size(r: &mut (impl Read + Seek)) -> Result<(u32, u32)> {
    let len = r.seek(SeekFrom::End(0))?;
    let top = boxes(r, 0..len)?;
    if top.first().is_none_or(|b| &b.0 != b"ftyp") || !top.iter().any(|b| &b.0 == b"mdat") {
        return Err(invalid());
    }
    let moov = top.into_iter().find(|b| &b.0 == b"moov").ok_or_else(invalid)?;
    for (_, trak) in boxes(r, moov.1)?.into_iter().filter(|b| &b.0 == b"trak") {
        for (_, tkhd) in boxes(r, trak)?.into_iter().filter(|b| &b.0 == b"tkhd") {
            if tkhd.end - tkhd.start < 84 {
                return Err(invalid());
            }
            // The last two fields are width and height as 16.16 fixed point; audio tracks have zeros.
            let mut size = [0u8; 8];
            r.seek(SeekFrom::Start(tkhd.end - 8))?;
            r.read_exact(&mut size)?;
            let width = u32::from(u16::from_be_bytes([size[0], size[1]]));
            let height = u32::from(u16::from_be_bytes([size[4], size[5]]));
            if width > 0 && height > 0 {
                return Ok((width, height));
            }
        }
    }
    Err(invalid())
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::io::Cursor;

    fn mp4_box(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        [&(body.len() as u32 + 8).to_be_bytes()[..], kind, body].concat()
    }

    /// The smallest file we accept: one video track, `payload` bytes of media data.
    pub fn sample(width: u16, height: u16, payload: usize) -> Vec<u8> {
        let mut tkhd = vec![0u8; 84];
        tkhd[76..78].copy_from_slice(&width.to_be_bytes());
        tkhd[80..82].copy_from_slice(&height.to_be_bytes());
        let trak = mp4_box(b"trak", &mp4_box(b"tkhd", &tkhd));
        [
            mp4_box(b"ftyp", b"isom\0\0\0\0"),
            mp4_box(b"moov", &trak),
            mp4_box(b"mdat", &vec![7; payload]),
        ]
        .concat()
    }

    #[test]
    fn accepts_only_whole_mp4_videos() {
        let good = sample(1920, 1080, 50);
        assert_eq!(video_size(&mut Cursor::new(&good)).unwrap(), (1920, 1080));
        for bad in [
            Vec::new(),
            b"<html>not a video</html>".to_vec(),
            good[..good.len() - 1].to_vec(),
            sample(0, 0, 50),
            mp4_box(b"ftyp", b"isom"),
            [mp4_box(b"ftyp", b"isom"), vec![0, 0, 0, 1], b"moov".to_vec(), vec![255; 8]].concat(),
        ] {
            assert!(video_size(&mut Cursor::new(&bad)).is_err());
        }
    }
}
