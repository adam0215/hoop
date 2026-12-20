//! Native startup policy. Run before creating storage or renderer threads.
use rune::CpuFirst;
use std::{env, path::PathBuf};

fn cache() -> Option<PathBuf> {
    let dir = if cfg!(target_os = "macos") {
        PathBuf::from(env::var_os("HOME")?).join("Library/Caches")
    } else if cfg!(target_os = "windows") {
        PathBuf::from(env::var_os("LOCALAPPDATA")?).join("Cache")
    } else {
        env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .filter(|dir| dir.is_absolute())
            .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")))?
    };
    dir.is_absolute().then(|| dir.join("Hoop"))
}

pub fn prepare() -> impl FnOnce() -> CpuFirst {
    // Rune walks dyld's image list synchronously on macOS, then prefetches
    // cold executable pages on a worker. Never record project or window data.
    rune_host::platform::image_pages::ask(cache().as_deref());
    #[cfg(not(target_os = "linux"))]
    rune::prewarm_gpu();

    #[cfg(target_os = "linux")]
    let device = {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let configured = [
                "WGPU_ADAPTER_NAME",
                "RUNE_GPU_BACKEND",
                "RUNE_CPU_FIRST",
                "VK_ICD_FILENAMES",
                "VK_DRIVER_FILES",
            ]
            .iter()
            .any(|key| env::var_os(key).is_some());
            let _ = tx.send(software_only(configured, |path| {
                std::path::Path::new(path).try_exists()
            }));
            prime_preferences();
        });
        rx
    };
    move || {
        #[cfg(target_os = "linux")]
        if device.recv().unwrap_or_default() {
            return CpuFirst::Only;
        }
        CpuFirst::Auto
    }
}

// Overlap Rune's cached GTK and GSettings lookups with X11 initialization.
// Only the device decision above is needed to start the event loop.
#[cfg(target_os = "linux")]
fn prime_preferences() {
    use rune_host::platform::{self, preferences};
    preferences::reduced_motion();
    preferences::double_click_interval();
    platform::caret_blink::current();
    preferences::increased_contrast_with(false);
    platform::text_scale::current();
    preferences::reduced_transparency();
    platform::hour_cycle::current();
    platform::scroll_bars::current();
    let _ = preferences::dark();
}

#[cfg(target_os = "linux")]
fn software_only(configured: bool, exists: impl Fn(&str) -> std::io::Result<bool>) -> bool {
    // Auto probes Vulkan even without a graphics device. Loading software
    // drivers can hold the loader lock while X11 initializes input.
    !configured
        && [
            "/dev/dri",
            "/dev/nvidiactl",
            "/dev/dxg",
            "/dev/mali0",
            "/dev/kgsl-3d0",
            "/dev/nvhost-ctrl-gpu",
        ]
        .iter()
        .all(|path| matches!(exists(path), Ok(false)))
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::software_only;

    #[test]
    fn skip_vulkan_only_when_all_devices_are_absent() {
        assert!(software_only(false, |_| Ok(false)));
        for device in ["/dev/dri", "/dev/nvidiactl", "/dev/dxg"] {
            assert!(!software_only(false, |path| Ok(path == device)));
        }
    }

    #[test]
    fn respect_explicit_configuration_and_unknown_devices() {
        assert!(!software_only(true, |_| Ok(false)));
        assert!(!software_only(false, |_| Err(
            std::io::ErrorKind::PermissionDenied.into()
        )));
    }
}
