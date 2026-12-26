//! Offline discovery. Standard installations take precedence over PATH entries.
//! Discovery never invokes an installer or downloads a renderer.
use std::path::{Path, PathBuf};

#[cfg(target_os = "linux")]
use super::user_home;
use super::{DetectedLocalRenderer, ExternalRendererKind};

fn classify(binary: PathBuf) -> DetectedLocalRenderer {
    let kind = if cfg!(target_os = "linux") && binary.starts_with("/snap") {
        ExternalRendererKind::SnapPackage
    } else {
        ExternalRendererKind::NativeBinary
    };
    DetectedLocalRenderer { kind, binary }
}

/// Reject working-directory and network paths before even asking the file system.
pub(super) fn local_path(path: &Path) -> bool {
    if !path.is_absolute() {
        return false;
    }
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        matches!(path.components().next(), Some(Component::Prefix(prefix))
            if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
    }
    #[cfg(not(windows))]
    {
        !path.as_os_str().as_encoded_bytes().starts_with(b"//")
    }
}

/// Auto-detects a local LibreOffice installation across Linux (native, Snap, Flatpak), macOS,
/// and Windows without requiring users to edit PATH manually.
pub fn detect_local_libreoffice() -> Option<DetectedLocalRenderer> {
    if let Some(value) = std::env::var_os("UDFORA_SOFFICE_PATH") {
        // An explicit choice must not redirect to another installation when unavailable.
        let path = PathBuf::from(value);
        return is_executable_file(&path).then(|| classify(path));
    }

    // Platform-specific standard install locations (GUI desktop sessions often have minimal PATH).
    #[cfg(target_os = "linux")]
    {
        for p in [
            "/usr/bin/soffice",
            "/usr/bin/libreoffice",
            "/usr/local/bin/soffice",
            "/usr/lib/libreoffice/program/soffice",
            "/usr/lib64/libreoffice/program/soffice",
        ] {
            let pb = PathBuf::from(p);
            if is_executable_file(&pb) {
                return Some(DetectedLocalRenderer {
                    kind: ExternalRendererKind::NativeBinary,
                    binary: pb,
                });
            }
        }
        // The Document Foundation's packages use versioned /opt/libreoffice* roots.
        if let Ok(dirs) = std::fs::read_dir("/opt") {
            let mut candidates: Vec<_> = dirs
                .take(512)
                .flatten()
                .filter(|entry| {
                    entry
                        .file_name()
                        .to_string_lossy()
                        .starts_with("libreoffice")
                })
                .map(|entry| entry.path().join("program/soffice"))
                .collect();
            candidates.sort_unstable();
            if let Some(found) = candidates.into_iter().rev().find(|p| is_executable_file(p)) {
                return Some(classify(found));
            }
        }
        for snap_p in [
            "/snap/bin/libreoffice",
            "/snap/libreoffice/current/opt/libreoffice/program/soffice",
        ] {
            let pb = PathBuf::from(snap_p);
            if is_executable_file(&pb) {
                return Some(DetectedLocalRenderer {
                    kind: ExternalRendererKind::SnapPackage,
                    binary: pb,
                });
            }
        }
        let flatpak_sys = Path::new("/var/lib/flatpak/app/org.libreoffice.LibreOffice");
        let flatpak_user =
            user_home().map(|h| h.join(".local/share/flatpak/app/org.libreoffice.LibreOffice"));
        if (flatpak_sys.exists() || flatpak_user.as_ref().is_some_and(|p| p.exists()))
            && let Some(fp_bin) = ["/usr/bin/flatpak", "/usr/local/bin/flatpak"]
                .map(PathBuf::from)
                .into_iter()
                .find(|p| is_executable_file(p))
                .or_else(|| which_executable_in_path("flatpak"))
        {
            return Some(DetectedLocalRenderer {
                kind: ExternalRendererKind::FlatpakApp,
                binary: fp_bin,
            });
        }
    }

    #[cfg(target_os = "macos")]
    {
        let mut mac_candidates = vec![
            PathBuf::from("/Applications/LibreOffice.app/Contents/MacOS/soffice"),
            PathBuf::from("/opt/homebrew/bin/soffice"),
            PathBuf::from("/usr/local/bin/soffice"),
        ];
        if let Some(home) = std::env::var_os("HOME") {
            mac_candidates.push(
                PathBuf::from(home).join("Applications/LibreOffice.app/Contents/MacOS/soffice"),
            );
        }
        for pb in mac_candidates {
            if is_executable_file(&pb) {
                return Some(DetectedLocalRenderer {
                    kind: ExternalRendererKind::NativeBinary,
                    binary: pb,
                });
            }
        }
    }

    #[cfg(target_os = "windows")]
    {
        let mut win_candidates = Vec::new();
        for env_key in [
            "ProgramW6432",
            "ProgramFiles",
            "ProgramFiles(Arm)",
            "ProgramFiles(x86)",
            "LOCALAPPDATA",
        ] {
            if let Some(base) = std::env::var_os(env_key) {
                win_candidates.push(PathBuf::from(&base).join(r"LibreOffice\program\soffice.com"));
                win_candidates.push(PathBuf::from(&base).join(r"LibreOffice\program\soffice.exe"));
                win_candidates
                    .push(PathBuf::from(&base).join(r"Programs\LibreOffice\program\soffice.com"));
                win_candidates
                    .push(PathBuf::from(&base).join(r"Programs\LibreOffice\program\soffice.exe"));
            }
        }
        for fallback in [
            r"C:\Program Files\LibreOffice\program\soffice.com",
            r"C:\Program Files\LibreOffice\program\soffice.exe",
            r"C:\Program Files (x86)\LibreOffice\program\soffice.com",
            r"C:\Program Files (x86)\LibreOffice\program\soffice.exe",
        ] {
            win_candidates.push(PathBuf::from(fallback));
        }
        for pb in win_candidates {
            if is_executable_file(&pb) {
                return Some(DetectedLocalRenderer {
                    kind: ExternalRendererKind::NativeBinary,
                    binary: pb,
                });
            }
        }
    }

    // Standard PATH lookup (prefer soffice.com on Windows to avoid detached console windows).
    #[cfg(target_os = "windows")]
    let path_names = ["soffice.com", "soffice.exe"];
    #[cfg(not(target_os = "windows"))]
    let path_names = ["soffice", "libreoffice"];

    for name in path_names {
        if let Some(found) = which_executable_in_path(name) {
            return Some(classify(found));
        }
    }

    None
}

fn which_executable_in_path(bin: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(bin);
        if is_executable_file(&candidate) {
            return Some(candidate);
        }
    }
    None
}

fn is_executable_file(path: &Path) -> bool {
    if !local_path(path) {
        return false;
    }
    #[cfg(windows)]
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("exe") || ext.eq_ignore_ascii_case("com"))
    {
        return false;
    }
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.is_file() && (meta.permissions().mode() & 0o111) != 0
    }
    #[cfg(not(unix))]
    {
        meta.is_file()
    }
}
