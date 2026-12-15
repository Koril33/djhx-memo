//! The initial native fill is set before the renderer can resolve matchMedia.
//! From then on the renderer supplies the resolved preference on every change.
use tauri::utils::config::Color;
use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows_sys::core::w;

pub(super) fn palette(dark: bool) -> Color {
    if dark {
        Color(0x24, 0x2a, 0x26, 255)
    } else {
        Color(0xf7, 0xf6, 0xf2, 255)
    }
}

fn system_dark() -> bool {
    let mut light = 1u32;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: the key and value strings are NUL-terminated, light has the
    // requested DWORD size and is writable for the duration of this call.
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&raw mut light).cast(),
            &mut size,
        )
    };
    result == 0 && light == 0
}

fn is_dark(theme: &str, system: impl FnOnce() -> bool) -> bool {
    match theme {
        "dark" => true,
        "light" => false,
        _ => system(),
    }
}

pub(super) fn initial(theme: &str) -> Color {
    palette(is_dark(theme, system_dark))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_preferences_override_system_and_match_css() {
        for os_dark in [false, true] {
            assert_eq!(is_dark("system", || os_dark), os_dark);
            assert!(is_dark("dark", || os_dark));
            assert!(!is_dark("light", || os_dark));
        }
        let css = include_str!("../../src/notebook-theme.css");
        for (dark, token) in [(true, "surface"), (false, "canvas")] {
            let Color(r, g, b, a) = palette(dark);
            assert_eq!(a, 255);
            assert!(css.contains(&format!("--{token}: #{r:02x}{g:02x}{b:02x};")));
        }
    }
}
