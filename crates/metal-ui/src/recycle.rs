//! Moves files to the Recycle Bin. When Windows would delete one for good instead, as it does on
//! network drives and with files too big for the bin, the file stays where it is. Also takes files
//! back out.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use windows::core::{implement, w, HRESULT, HSTRING, PCWSTR};
use windows::Win32::Foundation::{E_ABORT, ERROR_SHARING_VIOLATION};
use windows::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetVolumeNameForVolumeMountPointW, GetVolumePathNameW, MoveFileExW,
    MOVE_FILE_FLAGS,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL, COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
use windows::Win32::UI::Shell::{
    FileOperation, IFileOperation, IFileOperationProgressSink, IFileOperationProgressSink_Impl,
    IShellItem, SHCreateItemFromParsingName, COPYENGINE_E_SHARING_VIOLATION_SRC, FOFX_EARLYFAILURE,
    FOFX_RECYCLEONDELETE, FOF_ALLOWUNDO, FOF_NO_UI, SIGDN_FILESYSPATH, TSF_DELETE_RECYCLE_IF_POSSIBLE,
};

/// A file that was moved to the Recycle Bin.
#[derive(Debug, Clone)]
pub struct Recycled {
    /// Where it was.
    pub file: PathBuf,
    pub in_bin: PathBuf,
}

/// Puts a clip's files back where they were. The first one is the video: if it can't go back,
/// nothing does. Never replaces a file that's there now.
pub fn put_back(files: &[Recycled]) -> io::Result<()> {
    let Some((video, others)) = files.split_first() else { return Ok(()) };
    if video.file.exists() {
        return Err(io::Error::other("there's another file in its place"));
    }
    if !video.in_bin.exists() {
        return Err(io::Error::other("it isn't in the Recycle Bin any more"));
    }
    if let Some(folder) = video.file.parent() {
        std::fs::create_dir_all(folder)?;
    }
    // The video last, so it's never in the library without its details.
    for file in others {
        let _ = move_back(file);
    }
    move_back(video)
}

fn move_back(Recycled { file, in_bin }: &Recycled) -> io::Result<()> {
    // Unlike `std::fs::rename`, this fails if the file exists.
    unsafe { MoveFileExW(&HSTRING::from(in_bin.as_path()), &HSTRING::from(file.as_path()), MOVE_FILE_FLAGS(0))? };
    // `$R...` was the file, `$I...` is the note of where it came from.
    let name = in_bin.file_name().unwrap_or_default().to_string_lossy();
    if let Some(rest) = name.strip_prefix("$R") {
        let _ = std::fs::remove_file(in_bin.with_file_name(format!("$I{rest}")));
    }
    Ok(())
}

/// Where the file ended up inside the Recycle Bin, once it's there.
type Place = Arc<Mutex<Option<PathBuf>>>;

#[implement(IFileOperationProgressSink)]
struct OnlyToTheBin(Place);

type Item<'a> = Option<&'a IShellItem>;
type Done = windows::core::Result<()>;

#[allow(non_snake_case)]
impl IFileOperationProgressSink_Impl for OnlyToTheBin_Impl {
    fn PreDeleteItem(&self, flags: u32, _: Item) -> Done {
        // Without this flag, Windows is about to delete the file for good.
        if flags & TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32 == 0 {
            return Err(E_ABORT.into());
        }
        Ok(())
    }

    fn PostDeleteItem(&self, _: u32, _: Item, _: HRESULT, in_bin: Item) -> Done {
        if let Some(name) = in_bin.and_then(|i| unsafe { i.GetDisplayName(SIGDN_FILESYSPATH) }.ok()) {
            let path = unsafe { name.to_string() }.unwrap_or_default();
            unsafe { CoTaskMemFree(Some(name.as_ptr().cast())) };
            *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(path.into());
        }
        Ok(())
    }

    fn StartOperations(&self) -> Done { Ok(()) }
    fn FinishOperations(&self, _: HRESULT) -> Done { Ok(()) }
    fn PreRenameItem(&self, _: u32, _: Item, _: &PCWSTR) -> Done { Ok(()) }
    fn PostRenameItem(&self, _: u32, _: Item, _: &PCWSTR, _: HRESULT, _: Item) -> Done { Ok(()) }
    fn PreMoveItem(&self, _: u32, _: Item, _: Item, _: &PCWSTR) -> Done { Ok(()) }
    fn PostMoveItem(&self, _: u32, _: Item, _: Item, _: &PCWSTR, _: HRESULT, _: Item) -> Done { Ok(()) }
    fn PreCopyItem(&self, _: u32, _: Item, _: Item, _: &PCWSTR) -> Done { Ok(()) }
    fn PostCopyItem(&self, _: u32, _: Item, _: Item, _: &PCWSTR, _: HRESULT, _: Item) -> Done { Ok(()) }
    fn PreNewItem(&self, _: u32, _: Item, _: &PCWSTR) -> Done { Ok(()) }
    fn PostNewItem(&self, _: u32, _: Item, _: &PCWSTR, _: &PCWSTR, _: u32, _: HRESULT, _: Item) -> Done { Ok(()) }
    fn UpdateProgress(&self, _: u32, _: u32) -> Done { Ok(()) }
    fn ResetTimer(&self) -> Done { Ok(()) }
    fn PauseTimer(&self) -> Done { Ok(()) }
    fn ResumeTimer(&self) -> Done { Ok(()) }
}

fn refused() -> io::Error {
    io::Error::other("Windows can't put it in the Recycle Bin. To delete it for good, use Explorer")
}

/// The most the Recycle Bin of this file's drive holds. Windows deletes anything bigger for good,
/// and only its own dialog says so. 0 if the bin is turned off for the drive.
pub fn bin_capacity(path: &Path) -> io::Result<u64> {
    const MB: u64 = 1024 * 1024;
    let (mut mount, mut volume) = ([0u16; 1024], [0u16; 64]);
    let mut size = 0u64;
    unsafe {
        GetVolumePathNameW(&HSTRING::from(path), &mut mount)?;
        let mount = PCWSTR(mount.as_ptr());
        GetDiskFreeSpaceExW(mount, None, Some(&mut size), None)?;
        if GetVolumeNameForVolumeMountPointW(mount, &mut volume).is_err() {
            return Ok(0);
        }
    }
    let volume = String::from_utf16_lossy(&volume);
    let guid = volume.split(['{', '}']).nth(1).unwrap_or_default();
    let key = HSTRING::from(format!(
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\BitBucket\Volume\{{{guid}}}"
    ));
    let read = |name| {
        let (mut value, mut len) = (0u32, 4u32);
        let to = std::ptr::addr_of_mut!(value).cast();
        unsafe { RegGetValueW(HKEY_CURRENT_USER, &key, name, RRF_RT_REG_DWORD, None, Some(to), Some(&mut len)) }
            .is_ok()
            .then_some(value)
    };
    if read(w!("NukeOnDelete")) == Some(1) {
        return Ok(0);
    }
    // Windows starts with a little over 5% of the drive, and only notes it once the bin is used.
    Ok(read(w!("MaxCapacity")).map_or(size / 20, |mb| u64::from(mb) * MB))
}

/// Moves one file to the Recycle Bin and returns where it is now.
pub fn recycle(path: &Path) -> io::Result<PathBuf> {
    if std::fs::metadata(path)?.len() >= bin_capacity(path)? {
        return Err(refused());
    }
    // On its own thread: the shell handles window messages while it works, which the app's own
    // thread can't allow in the middle of drawing.
    std::thread::scope(|scope| {
        scope.spawn(|| unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
            let done = recycle_here(path);
            CoUninitialize();
            done
        })
        .join()
        .unwrap_or_else(|_| Err(io::Error::other("Windows couldn't use the Recycle Bin")))
    })
}

unsafe fn recycle_here(path: &Path) -> io::Result<PathBuf> {
    let place = Place::default();
    let sink: IFileOperationProgressSink = OnlyToTheBin(place.clone()).into();
    let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(path), None)?;
    let shell: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
    shell.SetOperationFlags(FOF_ALLOWUNDO | FOF_NO_UI | FOFX_RECYCLEONDELETE | FOFX_EARLYFAILURE)?;
    shell.DeleteItem(&item, &sink)?;
    let result = shell.PerformOperations();
    if let Some(place) = place.lock().unwrap_or_else(PoisonError::into_inner).take() {
        return Ok(place);
    }
    match result {
        // As the standard library reports it, so callers can wait for the file.
        Err(e) if e.code() == COPYENGINE_E_SHARING_VIOLATION_SRC => {
            Err(io::Error::from_raw_os_error(ERROR_SHARING_VIOLATION.0 as i32))
        }
        Err(e) if e.code() != E_ABORT => Err(e.into()),
        _ => Err(refused()),
    }
}
