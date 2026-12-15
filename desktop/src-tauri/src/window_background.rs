//! The initial native fill is set before the renderer can resolve matchMedia.
//! From then on the renderer supplies the resolved preference on every change.
use tauri::utils::config::Color;

pub(super) fn palette(dark: bool) -> Color {
    if dark {
        Color(0x24, 0x2a, 0x26, 255)
    } else {
        Color(0xf7, 0xf6, 0xf2, 255)
    }
}

#[cfg(windows)]
fn system_dark() -> bool {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
    use windows_sys::core::w;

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

#[cfg(target_os = "linux")]
fn system_dark() -> bool {
    use gtk::prelude::GtkSettingsExt;

    // Called on GTK's main thread before creating the window. Use the local
    // hint here; the asynchronous portal query can refine it after startup.
    gtk::Settings::default().is_some_and(|settings| {
        gtk_prefers_dark(
            settings.is_gtk_application_prefer_dark_theme(),
            settings.gtk_theme_name().as_deref(),
        )
    })
}

#[cfg(target_os = "linux")]
fn gtk_prefers_dark(prefer_dark: bool, name: Option<&str>) -> bool {
    prefer_dark || name.is_some_and(|s| s.to_ascii_lowercase().ends_with("-dark"))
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

    #[cfg(target_os = "linux")]
    #[test]
    fn gtk_startup_uses_the_dark_preference_or_a_dark_theme_name() {
        assert!(gtk_prefers_dark(true, None));
        assert!(gtk_prefers_dark(false, Some("Yaru-dark")));
        assert!(gtk_prefers_dark(false, Some("Adwaita-DARK")));
        assert!(!gtk_prefers_dark(false, Some("Darkroom")));
        assert!(!gtk_prefers_dark(false, Some("Yaru")));
        assert!(!gtk_prefers_dark(false, None));
    }

    #[test]
    fn explicit_startup_colors_do_not_query_the_system() {
        for (theme, expected) in [("dark", true), ("light", false)] {
            assert_eq!(
                is_dark(theme, || panic!("unexpected system query")),
                expected
            );
            assert_eq!(initial(theme), palette(expected));
        }
    }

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
