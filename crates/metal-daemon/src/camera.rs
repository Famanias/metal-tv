//! Finds cameras and reads their pictures, through Windows' own Media Foundation.

use crate::wasapi::ComGuard;
use metal_core::models::WebcamTarget;
use std::path::Path;
use windows::core::{s, w, Error, Interface, GUID, HRESULT, HSTRING, PCSTR, PCWSTR, PWSTR};
use windows::Win32::Foundation::{
    ERROR_BUSY, ERROR_DEVICE_NOT_CONNECTED, ERROR_DEVICE_REMOVED,
    ERROR_FILE_NOT_FOUND, ERROR_NO_SUCH_DEVICE, ERROR_NO_SYSTEM_RESOURCES, ERROR_PATH_NOT_FOUND,
    ERROR_SHARING_VIOLATION, E_ACCESSDENIED, HANDLE, HMODULE, WIN32_ERROR,
};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32,
};

/// One picture from a camera: BGRA, top row first, rows without padding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

/// An open camera. Dropping it closes the camera.
pub trait Camera {
    /// Waits for the next picture. An error means the camera is gone, worded for the user.
    fn next_picture(&mut self) -> Result<Picture, String>;
}

const NO_CAMERA: &str = "No camera found";
const UNPLUGGED: &str = "Camera is unplugged";
const NOT_WORKING: &str = "The camera isn't working";
const BAD_PICTURE: &str = "The camera's picture can't be used";

const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
const CURRENT_TYPE: u32 = MF_SOURCE_READER_CURRENT_TYPE_INDEX.0 as u32;

pub fn list_cameras() -> Vec<WebcamTarget> {
    let _com = ComGuard::new();
    let found = MediaFoundation::start().and_then(|mf| {
        let devices = mf.devices().map_err(|e| explain(&e))?;
        Ok(devices.iter().filter_map(describe).collect())
    });
    found.unwrap_or_else(|why| {
        tracing::warn!("Couldn't list cameras: {why}");
        Vec::new()
    })
}

/// Opens the camera with this ID, or the first one. Call it on the thread that reads from it.
pub fn open_camera(id: Option<&str>) -> Result<Box<dyn Camera>, String> {
    let com = ComGuard::new();
    let mf = MediaFoundation::start()?;
    let source = {
        // Gone before `mf` is handed over, or it could outlive Media Foundation.
        let devices = mf.devices().map_err(|e| explain(&e))?;
        let device = match id {
            Some(id) => devices
                .iter()
                .find(|d| describe(d).is_some_and(|c| c.id.eq_ignore_ascii_case(id)))
                .ok_or(UNPLUGGED)?,
            None => devices.first().ok_or(NO_CAMERA)?,
        };
        unsafe { device.ActivateObject() }
            .map(OpenSource)
            .map_err(|e| explain(&e))?
    };
    let reader = mf
        .reader(|options, out| unsafe {
            (mf.0.reader_from_source)(source.0.as_raw(), options, out)
        })
        .map_err(|e| explain(&e))?;
    Ok(Box::new(PictureReader::new(reader, Some(source), mf, com)?))
}

/// Reads a video file exactly as if it came from a camera, so tests don't need one.
#[doc(hidden)]
pub fn open_video(path: &Path) -> Result<Box<dyn Camera>, String> {
    let com = ComGuard::new();
    let mf = MediaFoundation::start()?;
    let url = HSTRING::from(path);
    let reader = mf
        .reader(|options, out| unsafe { (mf.0.reader_from_url)(PCWSTR(url.as_ptr()), options, out) })
        .map_err(|e| explain(&e))?;
    Ok(Box::new(PictureReader::new(reader, None, mf, com)?))
}

/// A picture size and speed that a camera offers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraFormat {
    pub width: u32,
    pub height: u32,
    pub fps: f64,
}

/// The usable formats' places in the list, best first: widescreen, nearest to 640x360 at 30 fps.
/// That's sharp enough for a corner of the picture, and 720p takes more than twice the processor time.
pub fn rank_formats(formats: &[CameraFormat]) -> Vec<usize> {
    let mut usable: Vec<usize> = (0..formats.len())
        .filter(|&i| is_sensible(formats[i].width, formats[i].height))
        .collect();
    let score = |i: usize| {
        let f = formats[i];
        (
            f.height > 720,
            f.fps < 24.9,
            f.width * 3 < f.height * 5,
            f.width.abs_diff(640) + f.height.abs_diff(360),
            ((f.fps - 30.0).abs() * 100.0) as u32,
        )
    };
    usable.sort_by_key(|&i| score(i));
    usable
}

/// Also what keeps 4K out, for its memory use.
fn is_sensible(width: u32, height: u32) -> bool {
    (16..3840).contains(&width) && (16..2160).contains(&height)
}

fn describe(device: &IMFActivate) -> Option<WebcamTarget> {
    let id = string(device, &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK)?;
    let name = string(device, &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME)
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| "Camera".into());
    Some(WebcamTarget { id, name })
}

fn string(device: &IMFActivate, key: &GUID) -> Option<String> {
    let mut text = PWSTR::null();
    let mut len = 0;
    unsafe {
        device.GetAllocatedString(key, &mut text, &mut len).ok()?;
        let out = String::from_utf16_lossy(std::slice::from_raw_parts(text.0, len as usize));
        CoTaskMemFree(Some(text.0 as _));
        Some(out)
    }
}

fn explain(e: &Error) -> String {
    let is = |codes: &[WIN32_ERROR]| codes.iter().any(|c| c.to_hresult() == e.code());
    let gone = [
        ERROR_DEVICE_NOT_CONNECTED,
        ERROR_DEVICE_REMOVED,
        ERROR_NO_SUCH_DEVICE,
        ERROR_FILE_NOT_FOUND,
        ERROR_PATH_NOT_FOUND,
    ];
    let busy = [ERROR_SHARING_VIOLATION, ERROR_BUSY, ERROR_NO_SYSTEM_RESOURCES];
    if e.code() == E_ACCESSDENIED {
        "Windows doesn't allow apps to use the camera"
    } else if e.code() == MF_E_VIDEO_RECORDING_DEVICE_INVALIDATED || is(&gone) {
        UNPLUGGED
    } else if e.code() == MF_E_VIDEO_RECORDING_DEVICE_PREEMPTED
        || e.code() == MF_E_HW_MFT_FAILED_START_STREAMING
        || is(&busy)
    {
        "Another app is using the camera"
    } else {
        tracing::warn!("Camera error: {e}");
        NOT_WORKING
    }
    .into()
}

pub(crate) type Raw = *mut core::ffi::c_void;

/// Media Foundation, running until this is dropped.
///
/// Its functions are looked up instead of linked. Linked ones would load its DLLs into every run of
/// the program, webcam or not, and it wouldn't start on editions of Windows that come without them.
struct MediaFoundation(Functions);

struct Functions {
    shutdown: unsafe extern "system" fn() -> HRESULT,
    create_attributes: unsafe extern "system" fn(*mut Option<IMFAttributes>, u32) -> HRESULT,
    create_media_type: unsafe extern "system" fn(*mut Option<IMFMediaType>) -> HRESULT,
    enum_devices:
        unsafe extern "system" fn(Raw, *mut *mut Option<IMFActivate>, *mut u32) -> HRESULT,
    reader_from_source:
        unsafe extern "system" fn(Raw, Raw, *mut Option<IMFSourceReader>) -> HRESULT,
    reader_from_url:
        unsafe extern "system" fn(PCWSTR, Raw, *mut Option<IMFSourceReader>) -> HRESULT,
}

/// Never unloaded, for the reason given at `ensure_mta`. Windows keeps most of Media Foundation loaded
/// after its first use anyway.
pub(crate) struct Library(HMODULE);

impl Library {
    pub(crate) fn load(name: PCWSTR) -> windows::core::Result<Self> {
        unsafe { LoadLibraryExW(name, HANDLE::default(), LOAD_LIBRARY_SEARCH_SYSTEM32) }.map(Self)
    }

    /// # Safety
    /// `F` must be the function pointer type of the function with this name.
    pub(crate) unsafe fn function<F: Copy>(&self, name: PCSTR) -> windows::core::Result<F> {
        const { assert!(size_of::<F>() == size_of::<usize>()) };
        let found = GetProcAddress(self.0, name).ok_or_else(Error::from_win32)?;
        Ok(std::mem::transmute_copy(&found))
    }
}

impl MediaFoundation {
    fn start() -> Result<Self, String> {
        Self::load().map_err(|e| {
            tracing::warn!("Media Foundation didn't start: {e}");
            "Windows' Media Feature Pack is missing".into()
        })
    }

    fn load() -> windows::core::Result<Self> {
        let plat = Library::load(w!("mfplat.dll"))?;
        let mf = Library::load(w!("mf.dll"))?;
        let readwrite = Library::load(w!("mfreadwrite.dll"))?;
        // SAFETY: The types are those of the functions in Microsoft's headers.
        unsafe {
            let startup: unsafe extern "system" fn(u32, u32) -> HRESULT =
                plat.function(s!("MFStartup"))?;
            let functions = Functions {
                shutdown: plat.function(s!("MFShutdown"))?,
                create_attributes: plat.function(s!("MFCreateAttributes"))?,
                create_media_type: plat.function(s!("MFCreateMediaType"))?,
                enum_devices: mf.function(s!("MFEnumDeviceSources"))?,
                reader_from_source: readwrite
                    .function(s!("MFCreateSourceReaderFromMediaSource"))?,
                reader_from_url: readwrite.function(s!("MFCreateSourceReaderFromURL"))?,
            };
            startup(MF_VERSION, MFSTARTUP_LITE).ok()?;
            Ok(Self(functions))
        }
    }

    fn attributes(&self) -> windows::core::Result<IMFAttributes> {
        let mut out = None;
        unsafe { (self.0.create_attributes)(&mut out, 1) }.ok()?;
        out.ok_or_else(Error::empty)
    }

    fn devices(&self) -> windows::core::Result<Vec<IMFActivate>> {
        let wanted = self.attributes()?;
        let mut list = std::ptr::null_mut();
        let mut count = 0;
        unsafe {
            wanted.SetGUID(
                &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
                &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
            )?;
            (self.0.enum_devices)(wanted.as_raw(), &mut list, &mut count).ok()?;
            let devices = (0..count as usize).filter_map(|i| (*list.add(i)).take()).collect();
            CoTaskMemFree(Some(list as _));
            Ok(devices)
        }
    }

    fn reader(
        &self,
        create: impl FnOnce(Raw, *mut Option<IMFSourceReader>) -> HRESULT,
    ) -> windows::core::Result<IMFSourceReader> {
        let options = self.attributes()?;
        unsafe { options.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)? };
        let mut out = None;
        create(options.as_raw(), &mut out).ok()?;
        out.ok_or_else(Error::empty)
    }
}

impl Drop for MediaFoundation {
    fn drop(&mut self) {
        let _ = unsafe { (self.0.shutdown)() };
    }
}

/// Without `Shutdown` the camera's light can stay on.
struct OpenSource(IMFMediaSource);

impl Drop for OpenSource {
    fn drop(&mut self) {
        let _ = unsafe { self.0.Shutdown() };
    }
}

/// Dropped from top to bottom: each part needs the ones below it.
struct PictureReader {
    reader: IMFSourceReader,
    layout: Layout,
    _source: Option<OpenSource>,
    mf: MediaFoundation,
    _com: ComGuard,
}

impl PictureReader {
    fn new(
        reader: IMFSourceReader,
        source: Option<OpenSource>,
        mf: MediaFoundation,
        com: ComGuard,
    ) -> Result<Self, String> {
        let mut this = Self { reader, layout: Layout::default(), _source: source, mf, _com: com };
        this.choose_format()?;
        Ok(this)
    }

    fn choose_format(&mut self) -> Result<(), String> {
        unsafe {
            let _ = self
                .reader
                .SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false);
            self.reader
                .SetStreamSelection(VIDEO, true)
                .map_err(|e| explain(&e))?;
        }
        let mut types = Vec::new();
        loop {
            match unsafe { self.reader.GetNativeMediaType(VIDEO, types.len() as u32) } {
                Ok(t) => types.push(t),
                Err(e) if e.code() == MF_E_NO_MORE_TYPES => break,
                Err(e) => return Err(explain(&e)),
            }
        }
        let formats: Vec<CameraFormat> = types.iter().map(format_of).collect();
        let mut first_error = None;
        // The best one can be in a codec that this computer lacks, so go on to the next.
        for i in rank_formats(&formats) {
            match self.use_format(&types[i], formats[i]) {
                Ok(()) => return Ok(()),
                Err(why) => first_error = first_error.or(Some(why)),
            }
        }
        Err(first_error.unwrap_or_else(|| BAD_PICTURE.into()))
    }

    fn use_format(&mut self, native: &IMFMediaType, format: CameraFormat) -> Result<(), String> {
        unsafe { self.reader.SetCurrentMediaType(VIDEO, None, native) }
            .map_err(|e| explain(&e))?;
        self.ask_for_rgb32()?;
        // Asking for RGB32 can make the reader switch to another of the camera's formats.
        let used = unsafe { self.reader.GetNativeMediaType(VIDEO, CURRENT_TYPE) }
            .map_err(|e| explain(&e))?;
        if format_of(&used) != format {
            tracing::warn!("Camera uses {:?} instead of {format:?}", format_of(&used));
            return Err(BAD_PICTURE.into());
        }
        Ok(())
    }

    fn ask_for_rgb32(&mut self) -> Result<(), String> {
        let ask = || unsafe {
            let mut wanted = None;
            (self.mf.0.create_media_type)(&mut wanted).ok()?;
            let wanted = wanted.ok_or_else(Error::empty)?;
            wanted.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            wanted.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
            self.reader.SetCurrentMediaType(VIDEO, None, &wanted)
        };
        ask().map_err(|e| explain(&e))?;
        self.read_layout()
    }

    fn read_layout(&mut self) -> Result<(), String> {
        let current =
            unsafe { self.reader.GetCurrentMediaType(VIDEO) }.map_err(|e| explain(&e))?;
        self.layout = Layout::of(&current).ok_or(BAD_PICTURE)?;
        Ok(())
    }
}

impl Camera for PictureReader {
    fn next_picture(&mut self) -> Result<Picture, String> {
        loop {
            let mut flags = 0;
            let mut sample: Option<IMFSample> = None;
            unsafe {
                self.reader.ReadSample(
                    VIDEO,
                    0,
                    None,
                    Some(&mut flags),
                    None,
                    Some(&mut sample),
                )
            }
            .map_err(|e| explain(&e))?;
            let has = |flag: MF_SOURCE_READER_FLAG| flags & flag.0 as u32 != 0;
            if has(MF_SOURCE_READERF_ERROR) || has(MF_SOURCE_READERF_ENDOFSTREAM) {
                return Err("The camera stopped".into());
            }
            if has(MF_SOURCE_READERF_NATIVEMEDIATYPECHANGED) {
                self.ask_for_rgb32()?;
                // A sample that came along may still have the old size.
                continue;
            }
            if has(MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED) {
                self.read_layout()?;
            }
            // There's no sample when the camera skipped one.
            let Some(sample) = sample else { continue };
            let buffer =
                unsafe { sample.ConvertToContiguousBuffer() }.map_err(|e| explain(&e))?;
            return read_buffer(&buffer, &self.layout);
        }
    }
}

fn read_buffer(buffer: &IMFMediaBuffer, layout: &Layout) -> Result<Picture, String> {
    unsafe {
        let mut data = std::ptr::null_mut();
        let mut len = 0;
        buffer
            .Lock(&mut data, None, Some(&mut len))
            .map_err(|e| explain(&e))?;
        let picture = if data.is_null() {
            None
        } else {
            layout.copy(std::slice::from_raw_parts(data, len as usize))
        };
        let _ = buffer.Unlock();
        picture.ok_or_else(|| BAD_PICTURE.into())
    }
}

/// Where the picture is inside a buffer of 32-bit pixels.
#[derive(Debug, Clone, Copy, Default)]
struct Layout {
    /// Bytes from one row to the next. Below 0 when the bottom row comes first.
    stride: i32,
    rows: u32,
    left: u32,
    top: u32,
    width: u32,
    height: u32,
}

impl Layout {
    fn of(media_type: &IMFMediaType) -> Option<Self> {
        let (width, rows) = pair(media_type, &MF_MT_FRAME_SIZE)?;
        if unsafe { media_type.GetGUID(&MF_MT_SUBTYPE) }.ok()? != MFVideoFormat_RGB32
            || !is_sensible(width, rows)
        {
            return None;
        }
        let stride = unsafe { media_type.GetUINT32(&MF_MT_DEFAULT_STRIDE) }
            .map_or(width as i32 * 4, |s| s as i32);
        let whole = Self { stride, rows, left: 0, top: 0, width, height: rows };
        Some(match visible_part(media_type) {
            Some((left, top, w, h)) if left + w <= width && top + h <= rows => {
                Self { left, top, width: w, height: h, ..whole }
            }
            _ => whole,
        })
    }

    fn copy(&self, data: &[u8]) -> Option<Picture> {
        let stride = self.stride.unsigned_abs() as usize;
        let row_bytes = self.width as usize * 4;
        let left = self.left as usize * 4;
        if stride < left + row_bytes {
            return None;
        }
        let mut bgra = Vec::with_capacity(row_bytes * self.height as usize);
        for y in self.top..self.top + self.height {
            let row = if self.stride < 0 { self.rows.checked_sub(y + 1)? } else { y };
            let start = row as usize * stride + left;
            bgra.extend_from_slice(data.get(start..start + row_bytes)?);
        }
        for pixel in bgra.chunks_exact_mut(4) {
            pixel[3] = 255;
        }
        Some(Picture { width: self.width, height: self.height, bgra })
    }
}

/// Left, top, width and height without the rows and columns a codec adds to round up the size.
fn visible_part(media_type: &IMFMediaType) -> Option<(u32, u32, u32, u32)> {
    let mut raw = [0u8; size_of::<MFVideoArea>()];
    let area: MFVideoArea = unsafe {
        media_type
            .GetBlob(&MF_MT_MINIMUM_DISPLAY_APERTURE, &mut raw, None)
            .ok()?;
        std::ptr::read_unaligned(raw.as_ptr().cast())
    };
    let left = area.OffsetX.value.try_into().ok()?;
    let top = area.OffsetY.value.try_into().ok()?;
    let width = area.Area.cx.try_into().ok()?;
    let height = area.Area.cy.try_into().ok()?;
    is_sensible(width, height).then_some((left, top, width, height))
}

fn format_of(media_type: &IMFMediaType) -> CameraFormat {
    let (width, height) = pair(media_type, &MF_MT_FRAME_SIZE).unwrap_or_default();
    let (frames, seconds) = pair(media_type, &MF_MT_FRAME_RATE).unwrap_or_default();
    CameraFormat { width, height, fps: f64::from(frames) / f64::from(seconds.max(1)) }
}

/// Windows keeps sizes and rates as two numbers in one.
fn pair(media_type: &IMFMediaType, key: &GUID) -> Option<(u32, u32)> {
    let both = unsafe { media_type.GetUINT64(key) }.ok()?;
    Some(((both >> 32) as u32, both as u32))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_padded_and_upside_down_buffers() {
        // Two rows of two pixels, with one pixel of padding.
        let data: Vec<u8> = (0..24).collect();
        let down = Layout { stride: 12, rows: 2, left: 0, top: 0, width: 2, height: 2 };
        let up = Layout { stride: -12, ..down };
        let first = [0, 1, 2, 255, 4, 5, 6, 255];
        let second = [12, 13, 14, 255, 16, 17, 18, 255];
        assert_eq!(down.copy(&data).unwrap().bgra, [first, second].concat());
        assert_eq!(up.copy(&data).unwrap().bgra, [second, first].concat());

        let cropped = Layout { left: 1, width: 1, height: 1, ..up };
        assert_eq!(cropped.copy(&data).unwrap().bgra, second[4..]);

        assert_eq!(down.copy(&data[..19]), None, "the buffer is too short");
        assert_eq!(Layout { stride: 4, ..down }.copy(&data), None);
    }

    #[test]
    fn explains_errors_in_plain_words() {
        let say = |code: HRESULT| explain(&code.into());
        assert_eq!(say(E_ACCESSDENIED), "Windows doesn't allow apps to use the camera");
        assert_eq!(say(MF_E_VIDEO_RECORDING_DEVICE_INVALIDATED), UNPLUGGED);
        assert_eq!(say(ERROR_NO_SYSTEM_RESOURCES.to_hresult()), "Another app is using the camera");
        assert_eq!(say(MF_E_INVALIDMEDIATYPE), NOT_WORKING);
    }
}
