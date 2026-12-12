//! The OS owns cost classification. Probe off the UI thread and fail closed.
#[cfg(windows)]
pub(super) fn elapsed_ms() -> u64 {
    // SAFETY: this query takes no pointers and includes suspend time.
    unsafe { windows::Win32::System::SystemInformation::GetTickCount64() }
}

#[cfg(target_os = "linux")]
pub(super) fn elapsed_ms() -> u64 {
    // procfs uptime includes suspend. A sandbox without procfs can still use
    // the monotonic fallback without trusting a user's wall clock.
    std::fs::read_to_string("/proc/uptime")
        .ok()
        .and_then(|s| s.split_whitespace().next()?.parse::<f64>().ok())
        .map(|uptime| (uptime * 1000.0) as u64)
        .unwrap_or_else(fallback_ms)
}

#[cfg(not(windows))]
fn fallback_ms() -> u64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START
        .get_or_init(std::time::Instant::now)
        .elapsed()
        .as_millis() as u64
}

#[cfg(not(any(windows, target_os = "linux")))]
pub(super) fn elapsed_ms() -> u64 {
    fallback_ms()
}

#[cfg(any(windows, test))]
fn classify_windows(connected: bool, cost: u32) -> &'static str {
    match (connected, cost) {
        (false, _) => "offline",
        (true, 1) => "unmetered",
        (true, 0) => "unknown",
        _ => "metered",
    }
}

#[cfg(any(target_os = "linux", test))]
fn classify_nm(state: u32, cost: u32) -> &'static str {
    match (state, cost) {
        (10 | 20 | 30 | 40 | 50, _) => "offline",
        (60 | 70, 2) => "unmetered",
        (60 | 70, 4) => "estimated",
        (60 | 70, 1 | 3) => "metered",
        _ => "unknown",
    }
}

#[cfg(windows)]
pub(super) fn probe() -> &'static str {
    use windows::{
        Win32::{
            Networking::NetworkListManager::{
                INetworkCostManager, INetworkListManager, NetworkListManager,
            },
            System::Com::{
                CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
            },
        },
        core::Interface,
    };
    // SAFETY: called only on a private worker. COM objects drop before the
    // balanced uninitialization, including on errors. NULL selects the default route.
    unsafe {
        if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
            return "unknown";
        }
        let result = (|| -> windows::core::Result<&'static str> {
            let list: INetworkListManager =
                CoCreateInstance(&NetworkListManager, None, CLSCTX_ALL)?;
            if !list.IsConnectedToInternet()?.as_bool() {
                return Ok("offline");
            }
            let manager: INetworkCostManager = list.cast()?;
            let mut cost = 0;
            manager.GetCost(&mut cost, std::ptr::null())?;
            Ok(classify_windows(true, cost))
        })();
        CoUninitialize();
        result.unwrap_or("unknown")
    }
}

#[cfg(target_os = "linux")]
pub(super) fn probe() -> &'static str {
    use gtk::{
        gio,
        glib::{Variant, variant::ToVariant},
    };
    const NM: &str = "org.freedesktop.NetworkManager";
    let read = || -> Option<&'static str> {
        let connection = gio::bus_get_sync(gio::BusType::System, gio::Cancellable::NONE).ok()?;
        let reply = connection
            .call_sync(
                Some(NM),
                "/org/freedesktop/NetworkManager",
                "org.freedesktop.DBus.Properties",
                "GetAll",
                Some(&(NM,).to_variant()),
                None,
                gio::DBusCallFlags::NO_AUTO_START,
                1500,
                gio::Cancellable::NONE,
            )
            .ok()?;
        let props = reply
            .child_value(0)
            .get::<std::collections::HashMap<String, Variant>>()?;
        Some(classify_nm(
            props.get("State")?.get()?,
            props.get("Metered")?.get()?,
        ))
    };
    read().unwrap_or("unknown")
}

#[cfg(not(any(windows, target_os = "linux")))]
pub(super) fn probe() -> &'static str {
    "unknown"
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn system_cost_is_not_a_wifi_guess() {
        assert_eq!(classify_windows(true, 1), "unmetered");
        assert_eq!(classify_windows(true, 0), "unknown");
        assert_eq!(classify_windows(false, 1), "offline");
        for flags in [2, 4, 0x10001, 0x20001, 0x40001, 0x80001] {
            assert_eq!(classify_windows(true, flags), "metered");
        }
        assert_eq!(classify_nm(70, 0), "unknown");
        assert_eq!(classify_nm(70, 1), "metered");
        assert_eq!(classify_nm(70, 2), "unmetered");
        assert_eq!(classify_nm(70, 3), "metered");
        assert_eq!(classify_nm(70, 4), "estimated");
        assert_eq!(classify_nm(20, 4), "offline");
    }
    #[test]
    fn live_probe_has_a_bounded_vocabulary() {
        let cost = std::thread::spawn(probe).join().unwrap();
        println!("System network classification {cost}");
        assert!(matches!(
            cost,
            "metered" | "unmetered" | "estimated" | "offline" | "unknown"
        ));
    }
}
