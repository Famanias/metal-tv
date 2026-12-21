use metal_core::brand::APP_NAME;
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

pub struct TrayHandle {
    _icon: Option<TrayIcon>,
}

impl TrayHandle {
    pub fn try_create() -> Self {
        // 16x16 amber-ring RGBA icon
        let mut rgba = vec![0u8; 16 * 16 * 4];
        for y in 0..16i32 {
            for x in 0..16i32 {
                let dx = x as f32 - 7.5;
                let dy = y as f32 - 7.5;
                let dist = (dx * dx + dy * dy).sqrt();
                let idx = ((y * 16 + x) * 4) as usize;
                if dist <= 6.5 {
                    if dist >= 4.2 {
                        rgba[idx..idx + 4].copy_from_slice(&[0xF5, 0x9E, 0x0B, 0xFF]);
                    } else {
                        rgba[idx..idx + 4].copy_from_slice(&[0x12, 0x14, 0x19, 0xFF]);
                    }
                }
            }
        }
        let icon = Icon::from_rgba(rgba, 16, 16).ok().and_then(|ic| {
            TrayIconBuilder::new()
                .with_tooltip(APP_NAME)
                .with_icon(ic)
                .build()
                .ok()
        });
        Self { _icon: icon }
    }
}
