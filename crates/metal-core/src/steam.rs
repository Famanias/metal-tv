use std::path::PathBuf;
use windows::core::w;
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ};

/// Where Steam is installed, if it is.
pub fn steam_folder() -> Option<PathBuf> {
    let (mut text, mut size) = ([0u16; 512], 1024u32);
    let read = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Valve\Steam"),
            w!("SteamPath"),
            RRF_RT_REG_SZ,
            None,
            Some(text.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    let text = &text[..(size as usize / 2).saturating_sub(1).min(text.len())];
    read.is_ok().then(|| PathBuf::from(String::from_utf16_lossy(text)))
}
