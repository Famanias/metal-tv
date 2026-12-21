/// Incremental ISO BMFF (fragmented MP4) box parser.
/// Separates the initialization segment (`ftyp` + `moov`) from media fragments (`moof` + `mdat`).
#[derive(Debug, Default)]
pub struct Fmp4Parser {
    buf: Vec<u8>,
    init_segment: Vec<u8>,
    init_complete: bool,
    pending_moof: Option<Vec<u8>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fmp4Event {
    InitSegment(Vec<u8>),
    Fragment(Vec<u8>),
}

impl Fmp4Parser {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn init_segment(&self) -> Option<&[u8]> {
        if self.init_complete {
            Some(&self.init_segment)
        } else {
            None
        }
    }

    /// Feeds raw bytes from an FFmpeg fMP4 stream and returns any completed init segment or fragments.
    pub fn push(&mut self, bytes: &[u8]) -> Vec<Fmp4Event> {
        self.buf.extend_from_slice(bytes);
        let mut events = Vec::new();

        loop {
            if self.buf.len() < 8 {
                break;
            }
            let size32 = u32::from_be_bytes([self.buf[0], self.buf[1], self.buf[2], self.buf[3]]);
            let box_type: [u8; 4] = [self.buf[4], self.buf[5], self.buf[6], self.buf[7]];

            let box_len: usize = if size32 == 1 {
                if self.buf.len() < 16 {
                    break;
                }
                let size64 = u64::from_be_bytes([
                    self.buf[8],
                    self.buf[9],
                    self.buf[10],
                    self.buf[11],
                    self.buf[12],
                    self.buf[13],
                    self.buf[14],
                    self.buf[15],
                ]);
                size64 as usize
            } else if size32 < 8 {
                // Invalid/corrupt box header; discard 1 byte to resync.
                self.buf.drain(..1);
                continue;
            } else {
                size32 as usize
            };

            if self.buf.len() < box_len {
                break;
            }

            let box_bytes: Vec<u8> = self.buf.drain(..box_len).collect();

            match &box_type {
                b"ftyp" => {
                    if !self.init_complete {
                        self.init_segment.extend_from_slice(&box_bytes);
                    }
                }
                b"moov" => {
                    if !self.init_complete {
                        self.init_segment.extend_from_slice(&box_bytes);
                        self.init_complete = true;
                        events.push(Fmp4Event::InitSegment(self.init_segment.clone()));
                    }
                }
                b"moof" => {
                    self.pending_moof = Some(box_bytes);
                }
                b"mdat" => {
                    if let Some(mut frag) = self.pending_moof.take() {
                        frag.extend_from_slice(&box_bytes);
                        events.push(Fmp4Event::Fragment(frag));
                    }
                }
                _ => {
                    // Other top-level boxes (e.g. free, sidx, mfra) are ignored for ring buffering.
                }
            }
        }

        events
    }
}
