use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::{Arc, RwLock};

use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits,
    GetObjectW, ReleaseDC,
};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::UI::Shell::{
    ExtractIconExW, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON, SHGetFileInfoW,
};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO};
use windows::core::PCWSTR;

/// Thread-safe in-memory cache of 32x32 PNG icons extracted from Windows executables.
#[derive(Clone, Default)]
pub struct IconCache {
    cache: Arc<RwLock<HashMap<String, Vec<u8>>>>,
}

impl IconCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get_or_extract_png(&self, exe_path: &str) -> Option<Vec<u8>> {
        if exe_path.is_empty() {
            return None;
        }
        if let Ok(r) = self.cache.read()
            && let Some(hit) = r.get(exe_path)
        {
            return Some(hit.clone());
        }

        let extracted = extract_exe_icon_png(exe_path)?;
        if let Ok(mut w) = self.cache.write() {
            w.insert(exe_path.to_string(), extracted.clone());
        }
        Some(extracted)
    }
}

pub fn extract_exe_icon_png(exe_path: &str) -> Option<Vec<u8>> {
    let wide: Vec<u16> = exe_path.encode_utf16().chain(std::iter::once(0)).collect();

    // 1. Fast, COM-free PE resource icon extraction
    let mut large_icon = HICON::default();
    let count =
        unsafe { ExtractIconExW(PCWSTR(wide.as_ptr()), 0, Some(&mut large_icon), None, 1) };
    if count > 0 && !large_icon.is_invalid() {
        let png = unsafe { hicon_to_png(large_icon) };
        unsafe {
            let _ = DestroyIcon(large_icon);
        }
        if png.is_some() {
            return png;
        }
    }

    // 2. Fallback to Shell icon extraction with COM initialized on this worker thread
    let com_hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let mut sfi = SHFILEINFOW::default();
    let res = unsafe {
        SHGetFileInfoW(
            PCWSTR(wide.as_ptr()),
            windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL,
            Some(&mut sfi),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON,
        )
    };
    let png = if res != 0 && !sfi.hIcon.is_invalid() {
        let out = unsafe { hicon_to_png(sfi.hIcon) };
        unsafe {
            let _ = DestroyIcon(sfi.hIcon);
        }
        out
    } else {
        None
    };

    if com_hr.is_ok() {
        unsafe {
            CoUninitialize();
        }
    }

    png
}

unsafe fn hicon_to_png(hicon: HICON) -> Option<Vec<u8>> {
    let mut icon_info = ICONINFO::default();
    if unsafe { GetIconInfo(hicon, &mut icon_info) }.is_err() {
        return None;
    }

    let result = (|| {
        if icon_info.hbmColor.is_invalid() {
            return None;
        }

        let mut bmp = BITMAP::default();
        let got = unsafe {
            GetObjectW(
                icon_info.hbmColor.into(),
                std::mem::size_of::<BITMAP>() as i32,
                Some(&mut bmp as *mut BITMAP as *mut c_void),
            )
        };
        if got == 0 || bmp.bmWidth <= 0 || bmp.bmHeight <= 0 {
            return None;
        }

        let width = bmp.bmWidth as u32;
        let height = bmp.bmHeight as u32;
        // GetDIBits requires the bitmap NOT to be selected into the DC.
        let hdc = unsafe { GetDC(None) };
        if hdc.is_invalid() {
            return None;
        }

        let mut bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width as i32,
                biHeight: -(height as i32), // top-down DIB
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };

        let mut bgra = vec![0u8; (width * height * 4) as usize];
        let lines = unsafe {
            GetDIBits(
                hdc,
                icon_info.hbmColor,
                0,
                height,
                Some(bgra.as_mut_ptr() as *mut c_void),
                &mut bmi,
                DIB_RGB_COLORS,
            )
        };

        if lines == 0 {
            unsafe {
                let _ = ReleaseDC(None, hdc);
            }
            return None;
        }

        // Check if color bitmap actually has non-zero alpha; if all alpha==0, apply AND mask
        let has_alpha = bgra.chunks_exact(4).any(|px| px[3] != 0);
        let mut mask_bgra = Vec::new();
        if !has_alpha && !icon_info.hbmMask.is_invalid() {
            mask_bgra.resize((width * height * 4) as usize, 0);
            let mut mask_bmi = bmi;
            let _ = unsafe {
                GetDIBits(
                    hdc,
                    icon_info.hbmMask,
                    0,
                    height,
                    Some(mask_bgra.as_mut_ptr() as *mut c_void),
                    &mut mask_bmi,
                    DIB_RGB_COLORS,
                )
            };
        }

        unsafe {
            let _ = ReleaseDC(None, hdc);
        }

        // Convert BGRA -> RGBA
        let mut rgba = Vec::with_capacity(bgra.len());
        for (i, px) in bgra.chunks_exact(4).enumerate() {
            let alpha = if has_alpha {
                px[3]
            } else if !mask_bgra.is_empty() {
                // In AND mask, white (255) = transparent, black (0) = opaque
                if mask_bgra[i * 4] > 128 { 0 } else { 255 }
            } else {
                255
            };
            rgba.push(px[2]); // R
            rgba.push(px[1]); // G
            rgba.push(px[0]); // B
            rgba.push(alpha);
        }

        let mut png_bytes = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut png_bytes, width, height);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().ok()?;
            writer.write_image_data(&rgba).ok()?;
        }
        Some(png_bytes)
    })();

    unsafe {
        if !icon_info.hbmColor.is_invalid() {
            let _ = DeleteObject(icon_info.hbmColor.into());
        }
        if !icon_info.hbmMask.is_invalid() {
            let _ = DeleteObject(icon_info.hbmMask.into());
        }
    }

    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn extracts_notepad_and_app_icons_as_valid_png() {
        let cache = IconCache::new();
        for candidate in [
            r"C:\Windows\System32\notepad.exe",
            r"C:\Program Files\Google\Chrome\Application\chrome.exe",
            r"C:\Program Files\AppControl\ui\AppControl.exe",
        ] {
            if Path::new(candidate).exists() {
                let png = cache
                    .get_or_extract_png(candidate)
                    .unwrap_or_else(|| panic!("{candidate} should yield an icon PNG"));
                assert!(png.len() > 100);
                assert!(png.starts_with(&[0x89, b'P', b'N', b'G']));
            }
        }
    }
}
