//! Runs the user's own LibreOffice as a short-lived, contained subprocess.
//!
//! The document has already been sanitized by [`crate::prepare`]. This module is the second line
//! of defense: a throwaway profile with macros and links disabled, network restrictions,
//! resource limits, a deadline, and process-tree and staging cleanup.
//! The trade-offs are recorded in `docs/LOCAL-RENDERING.md`.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, sync_channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use udfora_core::io_safe::read_file_bounded;
use udfora_core::{Locale, SecurityLimits, SourceFormat};

use crate::error::{ConvertError, Result};

const BWRAP: &str = "/usr/bin/bwrap";
const STAGING_PREFIX: &str = "udfora-lo-";
const STAGING_MARKER: &str = ".udfora-render-v1";
/// A staging directory older than this belongs to a run that was killed before it could clean
/// up. It must exceed the longest allowed render time.
const STALE_STAGING_AGE: Duration = Duration::from_secs(60 * 60);
/// How long killed processes may take to disappear before the call returns anyway.
const EXIT_GRACE: Duration = Duration::from_secs(3);
const MAX_RENDER_SECS: u64 = 600;
const POLL_INTERVAL: Duration = Duration::from_millis(25);
const STAGING_SIZE_CHECK_INTERVAL: Duration = Duration::from_millis(500);
/// LibreOffice peaks near 600 MiB of address space on a 100-page document.
const MAX_PROCESS_MEMORY_BYTES: u64 = 4 * 1024 * 1024 * 1024;
#[cfg(unix)]
const MAX_SINGLE_FILE_BYTES: u64 = 512 * 1024 * 1024;
const MAX_STAGING_BYTES: u64 = 1024 * 1024 * 1024;
const MAX_STAGING_FILES: usize = 20_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExternalRendererKind {
    NativeBinary,
    SnapPackage,
    FlatpakApp,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetectedLocalRenderer {
    pub kind: ExternalRendererKind,
    pub binary: PathBuf,
}

/// How the LibreOffice process is kept away from the network and the user's files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RendererContainment {
    /// Linux kernel namespaces through bubblewrap: no network interface, a private process tree,
    /// a read-only system, and an empty home directory.
    KernelSandbox,
    /// The Flatpak sandbox, started without network and home directory access.
    FlatpakSandbox,
    /// No kernel sandbox available: LibreOffice's own settings block links, and every connection
    /// is routed to a proxy address where nothing listens.
    BlockedProxy,
}

impl RendererContainment {
    /// `true` when the operating system, not LibreOffice's configuration, blocks the network.
    pub fn is_kernel_enforced(self) -> bool {
        matches!(self, Self::KernelSandbox | Self::FlatpakSandbox)
    }

    pub fn description(self, locale: Locale) -> &'static str {
        match (self, locale) {
            (Self::KernelSandbox, Locale::En) => {
                "LibreOffice runs in a sandbox without network access and cannot see your home folder."
            }
            (Self::KernelSandbox, Locale::Tr) => {
                "LibreOffice, ağ erişimi olmayan bir korumalı alanda çalışır ve ev klasörünüzü göremez."
            }
            (Self::FlatpakSandbox, Locale::En) => {
                "LibreOffice runs in its Flatpak sandbox without network access."
            }
            (Self::FlatpakSandbox, Locale::Tr) => {
                "LibreOffice, ağ erişimi kapalı Flatpak korumalı alanında çalışır."
            }
            (Self::BlockedProxy, Locale::En) => {
                "LibreOffice uses a restricted profile and proxy settings. The operating system does not enforce network isolation."
            }
            (Self::BlockedProxy, Locale::Tr) => {
                "LibreOffice kısıtlı profil ve vekil sunucu ayarlarıyla çalışır. İşletim sistemi düzeyinde ağ yalıtımı yok."
            }
        }
    }
}

/// Settings seeded into every throwaway profile. Each path exists in LibreOffice's registry
/// schema (`share/registry/main.xcd`); `UpdateCheck` ships only with builds that self-update.
///
/// - `Link`: Writer counts 0 = never, Calc counts 0 = always and 1 = never.
/// - `ooInetProxyType` 2 = manual. The `http_proxy` variables alone do not stop loopback traffic.
/// - `ExportFormFields`: field contents must be drawn on the page, because interactive PDF
///   widgets would be missing from the rasterized result.
const HARDENED_REGISTRY_XCU: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<oor:items xmlns:oor="http://openoffice.org/2001/registry" xmlns:xs="http://www.w3.org/2001/XMLSchema">
  <item oor:path="/org.openoffice.Office.Common/Security/Scripting">
    <prop oor:name="DisableMacrosExecution" oor:op="fuse"><value>true</value></prop>
    <prop oor:name="MacroSecurityLevel" oor:op="fuse"><value>3</value></prop>
    <prop oor:name="BlockUntrustedRefererLinks" oor:op="fuse"><value>true</value></prop>
    <prop oor:name="DisableActiveContent" oor:op="fuse"><value>true</value></prop>
  </item>
  <item oor:path="/org.openoffice.Office.Writer/Content/Update">
    <prop oor:name="Link" oor:op="fuse"><value>0</value></prop>
  </item>
  <item oor:path="/org.openoffice.Office.Calc/Content/Update">
    <prop oor:name="Link" oor:op="fuse"><value>1</value></prop>
  </item>
  <item oor:path="/org.openoffice.Office.Common/Misc">
    <prop oor:name="FirstRun" oor:op="fuse"><value>false</value></prop>
  </item>
  <item oor:path="/org.openoffice.Inet/Settings">
    <prop oor:name="ooInetProxyType" oor:op="fuse"><value>2</value></prop>
    <prop oor:name="ooInetHTTPProxyName" oor:op="fuse"><value>127.0.0.1</value></prop>
    <prop oor:name="ooInetHTTPProxyPort" oor:op="fuse"><value>1</value></prop>
    <prop oor:name="ooInetHTTPSProxyName" oor:op="fuse"><value>127.0.0.1</value></prop>
    <prop oor:name="ooInetHTTPSProxyPort" oor:op="fuse"><value>1</value></prop>
    <prop oor:name="ooInetNoProxy" oor:op="fuse"><value></value></prop>
  </item>
  <item oor:path="/org.openoffice.Office.Common/Filter/PDF/Export">
    <prop oor:name="UseLosslessCompression" oor:op="fuse"><value>true</value></prop>
    <prop oor:name="ReduceImageResolution" oor:op="fuse"><value>false</value></prop>
    <prop oor:name="ExportFormFields" oor:op="fuse"><value>false</value></prop>
  </item>
  <item oor:path="/org.openoffice.Office.Jobs/Jobs/org.openoffice.Office.Jobs:Job['UpdateCheck']/Arguments">
    <prop oor:name="AutoCheckEnabled" oor:op="fuse"><value>false</value></prop>
  </item>
</oor:items>
"#;

mod discovery;
pub use discovery::detect_local_libreoffice;

/// Path-free component information for the CLI and the desktop settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalRendererStatus {
    pub kind: ExternalRendererKind,
    pub containment: RendererContainment,
}

pub fn local_renderer_status() -> Option<LocalRendererStatus> {
    let renderer = detect_local_libreoffice()?;
    Some(LocalRendererStatus {
        kind: renderer.kind,
        containment: containment_for(&renderer),
    })
}

/// Reports how LibreOffice would be contained on this machine, or `None` without LibreOffice.
/// The first call starts a sandbox probe that takes well under a second.
pub fn local_renderer_containment() -> Option<RendererContainment> {
    local_renderer_status().map(|status| status.containment)
}

/// Converts sanitized document bytes to `"pdf"`, `"docx"`, or `"xlsx"` with the local
/// LibreOffice. The user's own LibreOffice profile is never read or written.
pub fn convert_via_isolated_libreoffice(
    input_bytes: &[u8],
    source_format: SourceFormat,
    target_ext: &str,
    limits: &SecurityLimits,
    cancel_flag: Option<&Arc<AtomicBool>>,
) -> Result<Vec<u8>> {
    let renderer = detect_local_libreoffice().ok_or_else(|| {
        ConvertError::LocalRendererUnavailable(format!(
            "{} -> {} local rendering requires LibreOffice (soffice) installed on this machine (no Microsoft Office or internet access required; Udfora never silently switches modes).",
            source_format.display_name(),
            target_ext.to_ascii_uppercase()
        ))
    })?;
    let containment = containment_for(&renderer);
    convert_with_renderer(
        &renderer,
        containment,
        input_bytes,
        source_format,
        target_ext,
        limits,
        cancel_flag,
    )
}

/// Like [`convert_via_isolated_libreoffice`] with an explicit renderer and containment, so the
/// weaker fallback can be exercised on machines where a sandbox is available.
pub fn convert_with_renderer(
    renderer: &DetectedLocalRenderer,
    containment: RendererContainment,
    input_bytes: &[u8],
    source_format: SourceFormat,
    target_ext: &str,
    limits: &SecurityLimits,
    cancel_flag: Option<&Arc<AtomicBool>>,
) -> Result<Vec<u8>> {
    if cancel_flag.is_some_and(|flag| flag.load(Ordering::Acquire)) {
        return Err(ConvertError::Cancelled);
    }
    // Integration fixtures also exercise the forward leg of DOCX → DOC → DOCX
    // and XLSX → XLS → XLSX. Never accept arbitrary filters or file names.
    let allowed = matches!(target_ext, "pdf" | "docx" | "xlsx")
        || matches!(
            (source_format, target_ext),
            (SourceFormat::Docx, "doc") | (SourceFormat::Xlsx, "xls")
        );
    if !discovery::local_path(&renderer.binary) || !allowed {
        return Err(ConvertError::LocalRendererUnavailable(
            "invalid local renderer or export type".into(),
        ));
    }
    if input_bytes.len() as u64 > limits.max_compressed_bytes {
        return Err(udfora_core::CoreError::SecurityLimitExceeded(
            "local rendering input exceeds the file limit".into(),
        )
        .into());
    }
    let base = staging_base(renderer.kind)?;
    remove_stale_staging_dirs(&base);
    let staging = StagingDir::create(&base)?;
    staging.write(
        "lo-profile/user/registrymodifications.xcu",
        HARDENED_REGISTRY_XCU.as_bytes(),
    )?;
    let input_name = format!("source.{}", source_format.default_extension());
    staging.write(&input_name, input_bytes)?;
    for dir in ["out", "home", "tmp"] {
        staging.create_dir(dir)?;
    }

    let mut arguments: Vec<OsString> = vec![
        format!(
            "-env:UserInstallation={}",
            path_to_file_uri(&staging.path().join("lo-profile"))
        )
        .into(),
    ];
    for flag in [
        "--headless",
        "--invisible",
        "--norestore",
        "--nolockcheck",
        "--nodefault",
        "--nofirststartwizard",
    ] {
        arguments.push(flag.into());
    }
    if source_format == SourceFormat::Html {
        // The default web view has no pages; the Writer import lays the text out on A4.
        arguments.push("--infilter=HTML (StarWriter)".into());
    }
    arguments.push("--convert-to".into());
    arguments.push(export_filter(source_format, target_ext).into());
    arguments.push("--outdir".into());
    arguments.push(staging.path().join("out").into());
    // A URI can never be mistaken for an option, whatever the temporary directory is called.
    arguments.push(path_to_file_uri(&staging.path().join(&input_name)).into());

    let mut command = contained_command(renderer, containment, staging.path(), &arguments);
    apply_environment(&mut command, renderer.kind, staging.path());

    let timeout = Duration::from_secs(limits.max_external_render_secs.clamp(1, MAX_RENDER_SECS));
    let status = run_to_completion(command, timeout, Some(staging.path()), cancel_flag)?;
    if !status.success() {
        return Err(ConvertError::LocalRendererUnavailable(format!(
            "local LibreOffice export exited with status {status}"
        )));
    }

    let output = staging
        .path()
        .join("out")
        .join(format!("source.{target_ext}"));
    let is_file = std::fs::symlink_metadata(&output).is_ok_and(|m| m.is_file());
    if !is_file {
        // LibreOffice exits with 0 even when it could not open the document.
        return Err(ConvertError::LocalRendererUnavailable(format!(
            "local LibreOffice could not open this {} document or export it as {}",
            source_format.display_name(),
            target_ext.to_ascii_uppercase()
        )));
    }
    read_file_bounded(&output, limits.max_compressed_bytes).map_err(|e| {
        ConvertError::LocalRendererUnavailable(format!(
            "rendered {target_ext} output could not be read safely: {e}"
        ))
    })
}

/// Names the export filter explicitly so a changed default in LibreOffice cannot alter the output.
fn export_filter(source: SourceFormat, target_ext: &str) -> String {
    match target_ext {
        "pdf" if source.is_spreadsheet() => "pdf:calc_pdf_Export".to_string(),
        "pdf" => "pdf:writer_pdf_Export".to_string(),
        "docx" => "docx:MS Word 2007 XML".to_string(),
        "xlsx" => "xlsx:Calc MS Excel 2007 XML".to_string(),
        other => other.to_string(),
    }
}

fn contained_command(
    renderer: &DetectedLocalRenderer,
    containment: RendererContainment,
    staging: &Path,
    arguments: &[OsString],
) -> Command {
    let mut command = if containment == RendererContainment::KernelSandbox {
        let mut sandbox = with_resource_limits(Path::new(BWRAP));
        sandbox.args(sandbox_arguments(&renderer.binary, staging));
        sandbox.arg("--").arg(&renderer.binary);
        sandbox
    } else {
        with_resource_limits(&renderer.binary)
    };
    if renderer.kind == ExternalRendererKind::FlatpakApp {
        command
            .args(["run", "--die-with-parent", "--command=soffice"])
            .args([
                "--unshare=network",
                "--nofilesystem=host",
                "--nofilesystem=home",
            ])
            .arg(format!("--filesystem={}:rw", staging.display()))
            .arg("org.libreoffice.LibreOffice");
    }
    command.args(arguments);
    command
}

/// Starts `program` through `sh` so that memory, file size, and core dump limits are already in
/// place before it runs. A limit the platform does not support (macOS has no address space
/// limit) is skipped; the deadline and the staging size check still apply.
#[cfg(unix)]
fn with_resource_limits(program: &Path) -> Command {
    let mut command = Command::new("/bin/sh");
    command
        .arg("-c")
        .arg(
            "command ulimit -c 0; command ulimit -f \"$1\"; command ulimit -v \"$2\"; shift 2; exec \"$@\"",
        )
        .arg("udfora-render")
        .arg((MAX_SINGLE_FILE_BYTES / 512).to_string())
        .arg((MAX_PROCESS_MEMORY_BYTES / 1024).to_string())
        .arg(program);
    command
}

#[cfg(not(unix))]
fn with_resource_limits(program: &Path) -> Command {
    Command::new(program)
}

/// bubblewrap arguments for a sandbox in which the system is read-only, homes and removable
/// media are empty, and only the staging directory can be written.
fn sandbox_arguments(binary: &Path, staging: &Path) -> Vec<OsString> {
    let mut args: Vec<OsString> = Vec::new();
    let mut add = |parts: &[&std::ffi::OsStr]| args.extend(parts.iter().map(OsString::from));
    for flag in [
        "--unshare-user-try",
        "--unshare-net",
        "--unshare-pid",
        "--unshare-ipc",
        "--unshare-uts",
        "--die-with-parent",
        "--new-session",
    ] {
        add(&[flag.as_ref()]);
    }
    add(&["--cap-drop".as_ref(), "ALL".as_ref()]);
    add(&["--ro-bind".as_ref(), "/".as_ref(), "/".as_ref()]);
    add(&["--dev".as_ref(), "/dev".as_ref()]);
    add(&["--proc".as_ref(), "/proc".as_ref()]);

    let home = user_home();
    let mut hidden: Vec<PathBuf> = [
        "/home", "/root", "/run", "/tmp", "/var/tmp", "/mnt", "/media", "/srv",
    ]
    .iter()
    .map(PathBuf::from)
    .collect();
    hidden.extend(home.clone());
    hidden.retain(|dir| {
        std::fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir()) && dir != Path::new("/")
    });
    for dir in &hidden {
        add(&["--tmpfs".as_ref(), dir.as_os_str()]);
    }

    // LibreOffice installed below a hidden directory, and fonts the user installed for
    // themselves, have to stay visible.
    let mut visible = Vec::new();
    if let Ok(resolved) = binary.canonicalize()
        && hidden.iter().any(|dir| resolved.starts_with(dir))
        && let Some(program_dir) = resolved.parent()
    {
        let root = if program_dir.ends_with("program") {
            program_dir.parent().unwrap_or(program_dir)
        } else {
            program_dir
        };
        visible.push(root.to_path_buf());
    }
    visible.extend(user_font_dirs());
    for dir in &visible {
        add(&["--ro-bind-try".as_ref(), dir.as_os_str(), dir.as_os_str()]);
    }
    add(&["--bind".as_ref(), staging.as_os_str(), staging.as_os_str()]);
    add(&["--chdir".as_ref(), staging.as_os_str()]);
    args
}

fn containment_for(renderer: &DetectedLocalRenderer) -> RendererContainment {
    static PROBED: Mutex<Option<(PathBuf, RendererContainment)>> = Mutex::new(None);

    if renderer.kind == ExternalRendererKind::FlatpakApp {
        return RendererContainment::FlatpakSandbox;
    }
    // Snap applications start through a setuid helper that cannot run inside a user namespace.
    if !cfg!(target_os = "linux") || renderer.kind == ExternalRendererKind::SnapPackage {
        return RendererContainment::BlockedProxy;
    }
    let mut probed = PROBED.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((binary, containment)) = probed.as_ref()
        && *binary == renderer.binary
    {
        return *containment;
    }
    let containment = if sandbox_can_start(&renderer.binary) {
        RendererContainment::KernelSandbox
    } else {
        RendererContainment::BlockedProxy
    };
    *probed = Some((renderer.binary.clone(), containment));
    containment
}

/// Distributions restrict unprivileged namespaces in different ways, so availability is decided
/// by starting the real sandbox once and checking that LibreOffice is executable inside it.
fn sandbox_can_start(binary: &Path) -> bool {
    let is_appimage = binary
        .canonicalize()
        .ok()
        .and_then(|p| p.extension().map(|e| e.eq_ignore_ascii_case("appimage")))
        .unwrap_or(false);
    // An AppImage mounts itself with a setuid helper that is unavailable in the sandbox.
    if is_appimage {
        return false;
    }
    let Ok(base) = staging_base(ExternalRendererKind::NativeBinary) else {
        return false;
    };
    let Ok(staging) = StagingDir::create(&base) else {
        return false;
    };
    let mut probe = Command::new(BWRAP);
    probe.env_clear().env("PATH", "/usr/bin:/bin");
    probe
        .args(sandbox_arguments(binary, staging.path()))
        .args(["--", "/bin/sh", "-c", "test -x \"$1\" && : > probe", "sh"])
        .arg(binary);
    run_to_completion(probe, Duration::from_secs(5), None, None)
        .is_ok_and(|status| status.success())
        && staging.path().join("probe").is_file()
}

fn apply_environment(command: &mut Command, kind: ExternalRendererKind, staging: &Path) {
    let home = staging.join("home");
    let tmp = staging.join("tmp");
    // A native LibreOffice gets a minimal environment, so neither desktop session handles nor
    // secrets held in variables reach it. Snap and Flatpak launchers need theirs to start.
    if kind == ExternalRendererKind::NativeBinary {
        command.env_clear();
        for (key, value) in std::env::vars_os() {
            let name = key.to_string_lossy();
            if matches!(
                name.as_ref(),
                "LANG" | "LANGUAGE" | "TZ" | "FONTCONFIG_FILE" | "FONTCONFIG_PATH"
            ) || name.starts_with("LC_")
                || (cfg!(windows)
                    && matches!(
                        name.to_ascii_uppercase().as_str(),
                        "SYSTEMROOT"
                            | "SYSTEMDRIVE"
                            | "WINDIR"
                            | "PROGRAMFILES"
                            | "PROGRAMFILES(X86)"
                            | "PROGRAMW6432"
                            | "COMMONPROGRAMFILES"
                            | "COMMONPROGRAMFILES(X86)"
                            | "COMSPEC"
                            | "PROGRAMDATA"
                    ))
            {
                command.env(&key, value);
            }
        }
        // Never resolve auxiliary tools next to a selected document.
        #[cfg(unix)]
        command.env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin");
        #[cfg(windows)]
        if let Some(root) = std::env::var_os("SystemRoot").map(PathBuf::from) {
            command.env("PATH", root.join("System32"));
        }
        command.current_dir(staging);
        for key in [
            "HOME",
            "XDG_CONFIG_HOME",
            "XDG_CACHE_HOME",
            "USERPROFILE",
            "APPDATA",
            "LOCALAPPDATA",
        ] {
            command.env(key, &home);
        }
        for key in ["TMPDIR", "TEMP", "TMP"] {
            command.env(key, &tmp);
        }
        link_user_fonts(&home);
    }
    command.env("SAL_USE_VCLPLUGIN", "svp");
    // Printer discovery can otherwise contact a local CUPS service during PDF export.
    #[cfg(unix)]
    command.env("CUPS_SERVER", tmp.join("no-printer.sock"));
    for key in [
        "http_proxy",
        "https_proxy",
        "HTTP_PROXY",
        "HTTPS_PROXY",
        "ALL_PROXY",
    ] {
        command.env(key, "http://127.0.0.1:1");
    }
    command.env("NO_PROXY", "").env("no_proxy", "");
}

fn user_home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|home| home.is_absolute())
}

/// Fonts installed for one user live below the home directory that the sandbox hides. Without
/// them LibreOffice substitutes other fonts and every line break moves.
fn user_font_dirs() -> Vec<PathBuf> {
    if !cfg!(target_os = "linux") {
        return Vec::new();
    }
    user_home()
        .into_iter()
        .flat_map(|home| [home.join(".fonts"), home.join(".local/share/fonts")])
        .filter(|dir| dir.is_dir())
        .collect()
}

#[cfg(unix)]
fn link_user_fonts(isolated_home: &Path) {
    let Some(home) = user_home() else { return };
    for dir in user_font_dirs() {
        if let Ok(relative) = dir.strip_prefix(&home) {
            let link = isolated_home.join(relative);
            // A missing link only means the affected font is substituted.
            let _ = link.parent().map(std::fs::create_dir_all);
            let _ = std::os::unix::fs::symlink(&dir, link);
        }
    }
}

#[cfg(not(unix))]
fn link_user_fonts(_isolated_home: &Path) {}

/// Runs `command` until it exits, the deadline passes, the caller cancels, or it fills the
/// staging directory. On every path the complete process tree is gone before this returns.
fn run_to_completion(
    mut command: Command,
    timeout: Duration,
    staging: Option<&Path>,
    cancel_flag: Option<&Arc<AtomicBool>>,
) -> Result<ExitStatus> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    process_tree::prepare(&mut command);
    let launch_error = |e: std::io::Error| {
        ConvertError::LocalRendererUnavailable(format!(
            "failed to launch local LibreOffice renderer: {e}"
        ))
    };
    #[cfg(unix)]
    let mut child = command.spawn().map_err(launch_error)?;
    // Keep an OS handle to this invocation's job. The renderer must never be
    // relaunched without limits if the OS refuses job assignment.
    #[cfg(windows)]
    let (mut child, job) = job_limits::Limits::new()
        .process_memory(MAX_PROCESS_MEMORY_BYTES)
        .spawn(&mut command)
        .map_err(launch_error)?;
    let all_exited = child.stdout.take().map(signal_when_closed);
    let mut tree = ProcessTree {
        child,
        all_exited,
        #[cfg(windows)]
        job: Some(job),
    };
    let deadline = Instant::now() + timeout;
    let mut next_size_check = Instant::now() + STAGING_SIZE_CHECK_INTERVAL;

    // Dropping `tree` on any return below kills whatever is still running.
    loop {
        let exited = process_tree::has_exited(&mut tree.child).map_err(|e| {
            ConvertError::LocalRendererUnavailable(format!(
                "failed waiting on local LibreOffice renderer: {e}"
            ))
        })?;
        if exited {
            process_tree::kill(&mut tree.child);
            return tree.child.wait().map_err(|e| {
                ConvertError::LocalRendererUnavailable(format!(
                    "failed waiting on local LibreOffice renderer: {e}"
                ))
            });
        }
        if cancel_flag.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
            return Err(ConvertError::Cancelled);
        }
        let now = Instant::now();
        if now >= deadline {
            return Err(ConvertError::LocalRendererUnavailable(format!(
                "local LibreOffice renderer timed out after {} seconds and was terminated",
                timeout.as_secs()
            )));
        }
        if let Some(dir) = staging
            && now >= next_size_check
        {
            if exceeds_staging_budget(dir) {
                return Err(ConvertError::LocalRendererUnavailable(
                    "local LibreOffice renderer used too much temporary disk space and was terminated"
                        .to_string(),
                ));
            }
            next_size_check = now + STAGING_SIZE_CHECK_INTERVAL;
        }
        std::thread::sleep(POLL_INTERVAL);
    }
}

/// `soffice` is a launcher: the document is processed by a grandchild that survives when only
/// the direct child is killed.
struct ProcessTree {
    child: Child,
    all_exited: Option<Receiver<()>>,
    #[cfg(windows)]
    job: Option<job_limits::Guard>,
}

impl Drop for ProcessTree {
    fn drop(&mut self) {
        #[cfg(windows)]
        drop(self.job.take());
        process_tree::kill(&mut self.child);
        let _ = self.child.wait();
        if let Some(all_exited) = &self.all_exited {
            let _ = all_exited.recv_timeout(EXIT_GRACE);
        }
    }
}

/// Every process of the tree inherits the same pipe as standard output, so its end is reached
/// when the last of them is gone, including those inside the sandbox's own PID namespace.
fn signal_when_closed(mut stdout: ChildStdout) -> Receiver<()> {
    let (sender, receiver) = sync_channel(1);
    std::thread::spawn(move || {
        let _ = std::io::copy(&mut stdout, &mut std::io::sink());
        let _ = sender.send(());
    });
    receiver
}

#[cfg(unix)]
mod process_tree {
    use std::os::unix::process::CommandExt;
    use std::process::{Child, Command};

    use rustix::process::{Pid, Signal, WaitId, WaitIdOptions, kill_process_group, waitid};

    /// Puts the child into its own process group, whose ID equals the child's PID.
    pub(super) fn prepare(command: &mut Command) {
        command.process_group(0);
    }

    fn group_of(child: &Child) -> Option<Pid> {
        i32::try_from(child.id()).ok().and_then(Pid::from_raw)
    }

    /// Checks for exit without reaping, so the PID still names our group when it is killed.
    pub(super) fn has_exited(child: &mut Child) -> std::io::Result<bool> {
        let Some(pid) = group_of(child) else {
            return child.try_wait().map(|status| status.is_some());
        };
        let options = WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT;
        match waitid(WaitId::Pid(pid), options) {
            Ok(status) => Ok(status.is_some()),
            Err(rustix::io::Errno::INTR) => Ok(false),
            Err(e) => Err(e.into()),
        }
    }

    pub(super) fn kill(child: &mut Child) {
        // An error means the child was already reaped, so its PID may belong to someone else.
        if has_exited(child).is_err() {
            return;
        }
        if let Some(group) = group_of(child) {
            let _ = kill_process_group(group, Signal::KILL);
        }
    }
}

#[cfg(windows)]
mod process_tree {
    use std::os::windows::process::CommandExt;
    use std::process::{Child, Command};

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    pub(super) fn prepare(command: &mut Command) {
        command.creation_flags(CREATE_NO_WINDOW);
    }

    pub(super) fn has_exited(child: &mut Child) -> std::io::Result<bool> {
        child.try_wait().map(|status| status.is_some())
    }

    /// Dropping the job closes the whole assigned tree. Only touch this launcher's handle.
    pub(super) fn kill(child: &mut Child) {
        let _ = child.kill();
    }
}

/// A separate private workspace for each LibreOffice process.
struct StagingDir(tempfile::TempDir);

impl StagingDir {
    fn create(base: &Path) -> Result<Self> {
        let mut builder = tempfile::Builder::new();
        builder.prefix(STAGING_PREFIX);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            // Apply the mode during creation, before staging any document bytes.
            builder.permissions(std::fs::Permissions::from_mode(0o700));
        }
        let dir = builder
            .tempdir_in(base)
            .map(Self)
            .map_err(|e| staging_error("create", &e))?;
        dir.write(STAGING_MARKER, &[])?;
        Ok(dir)
    }

    fn path(&self) -> &Path {
        self.0.path()
    }

    fn create_dir(&self, relative: impl AsRef<Path>) -> Result<()> {
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder
            .recursive(true)
            .create(self.path().join(relative))
            .map_err(|e| staging_error("create", &e))
    }

    fn write(&self, relative: &str, bytes: &[u8]) -> Result<()> {
        use std::io::Write;
        if let Some(parent) = Path::new(relative).parent() {
            self.create_dir(parent)?;
        }
        let mut options = std::fs::OpenOptions::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        options
            .write(true)
            .create_new(true)
            .open(self.path().join(relative))
            .and_then(|mut file| file.write_all(bytes))
            .map_err(|e| staging_error("write", &e))
    }
}

impl Drop for StagingDir {
    fn drop(&mut self) {
        // Virus scanners and dying processes can hold a file for a moment; a leftover copy of
        // the document is worth a few retries before `TempDir` makes its own, silent attempt.
        for _ in 0..50 {
            match std::fs::remove_dir_all(self.path()) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                    std::thread::sleep(Duration::from_millis(20));
                }
                _ => break,
            }
        }
    }
}

fn staging_error(action: &str, error: &std::io::Error) -> ConvertError {
    ConvertError::LocalRendererUnavailable(format!(
        "failed to {action} the temporary rendering directory: {error}"
    ))
}

fn staging_base(kind: ExternalRendererKind) -> Result<PathBuf> {
    // A confined Snap has a private /tmp and may not read hidden directories in the home
    // directory; its own common data directory is the one place both sides can use.
    if kind == ExternalRendererKind::SnapPackage
        && let Some(home) = user_home()
    {
        let base = home.join("snap/libreoffice/common");
        std::fs::create_dir_all(&base).map_err(|e| staging_error("create", &e))?;
        return Ok(base);
    }
    let base = std::env::temp_dir();
    // Bind mounts need the real path; on Windows this would add a `\\?\` prefix instead.
    let resolved = if cfg!(unix) {
        base.canonicalize()
    } else {
        std::path::absolute(&base)
    };
    resolved.map_err(|e| staging_error("locate", &e))
}

/// Deletes copies of documents that an earlier, killed run left behind.
fn remove_stale_staging_dirs(base: &Path) {
    let Ok(entries) = std::fs::read_dir(base) else {
        return;
    };
    let now = SystemTime::now();
    for entry in entries.flatten() {
        if !entry
            .file_name()
            .to_string_lossy()
            .starts_with(STAGING_PREFIX)
        {
            continue;
        }
        let Ok(meta) = std::fs::symlink_metadata(entry.path()) else {
            continue;
        };
        let is_stale = meta
            .modified()
            .ok()
            .and_then(|modified| now.duration_since(modified).ok())
            .is_some_and(|age| age > STALE_STAGING_AGE);
        // A matching prefix alone does not establish that the directory is ours.
        if meta.is_dir()
            && is_stale
            && is_owned_by_current_user(&meta)
            && std::fs::symlink_metadata(entry.path().join(STAGING_MARKER))
                .is_ok_and(|m| m.is_file() && m.len() == 0 && is_owned_by_current_user(&m))
        {
            // Best effort: a directory that cannot be removed does not affect this conversion.
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

#[cfg(unix)]
fn is_owned_by_current_user(meta: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    meta.uid() == rustix::process::geteuid().as_raw()
}

#[cfg(not(unix))]
fn is_owned_by_current_user(_meta: &std::fs::Metadata) -> bool {
    // The Windows temporary directory is already per user.
    true
}

fn exceeds_staging_budget(root: &Path) -> bool {
    let mut pending = vec![root.to_path_buf()];
    let (mut bytes, mut files) = (0u64, 0usize);
    while let Some(dir) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            // `DirEntry::metadata` does not follow symlinks, so linked font directories are free.
            let Ok(meta) = entry.metadata() else { continue };
            files += 1;
            if meta.is_dir() {
                pending.push(entry.path());
            } else {
                bytes = bytes.saturating_add(meta.len());
            }
            if bytes > MAX_STAGING_BYTES || files > MAX_STAGING_FILES {
                return true;
            }
        }
    }
    false
}

/// Converts a filesystem path into a properly percent-encoded RFC 8089 `file://` URI,
/// stripping Windows `\\?\` extended-length prefixes and encoding spaces, `#`, `%`, and
/// non-ASCII (e.g. Turkish UTF-8) bytes safely so LibreOffice never falls back to the user profile.
pub fn path_to_file_uri(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let stripped = if let Some(unc) = raw.strip_prefix(r"\\?\UNC\") {
        return format!(
            "file://{}",
            percent_encode_uri_path(&unc.replace('\\', "/"))
        );
    } else if let Some(local) = raw.strip_prefix(r"\\?\") {
        local.replace('\\', "/")
    } else {
        raw.replace('\\', "/")
    };

    let encoded = percent_encode_uri_path(&stripped);
    if encoded.starts_with('/') {
        format!("file://{encoded}")
    } else {
        format!("file:///{encoded}")
    }
}

fn percent_encode_uri_path(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for (idx, b) in s.bytes().enumerate() {
        // Keep RFC 3986 unreserved + '/' + Windows drive colon (e.g. C:/)
        let is_drive_colon = b == b':' && idx == 1 && s.as_bytes()[0].is_ascii_alphabetic();
        if b.is_ascii_alphanumeric()
            || matches!(b, b'-' | b'.' | b'_' | b'~' | b'/')
            || is_drive_colon
        {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn windows_job_cancels_the_private_renderer_on_timeout() {
        const CHILD: &str = "UDFORA_TEST_JOB_CHILD";
        if std::env::var_os(CHILD).is_some() {
            std::thread::sleep(Duration::from_secs(30));
            return;
        }
        let mut sample = Command::new(std::env::current_exe().unwrap());
        sample
            .args([
                "--exact",
                "external_renderer::tests::windows_job_cancels_the_private_renderer_on_timeout",
            ])
            .env(CHILD, "1");
        let started = Instant::now();
        let error = run_to_completion(sample, Duration::from_secs(1), None, None).unwrap_err();
        assert!(
            matches!(error, ConvertError::LocalRendererUnavailable(text) if text.contains("timed out"))
        );
        assert!(started.elapsed() < Duration::from_secs(15));
    }

    #[test]
    fn refuses_unsupported_export_and_oversize_or_cancelled_input_before_launch() {
        let renderer = DetectedLocalRenderer {
            kind: ExternalRendererKind::NativeBinary,
            binary: std::env::current_exe().unwrap(),
        };
        let run = |target, cancelled| {
            convert_with_renderer(
                &renderer,
                RendererContainment::BlockedProxy,
                b"limit",
                SourceFormat::Docx,
                target,
                &SecurityLimits {
                    max_compressed_bytes: 4,
                    ..SecurityLimits::default()
                },
                Some(&Arc::new(AtomicBool::new(cancelled))),
            )
        };
        assert!(matches!(run("pdf", true), Err(ConvertError::Cancelled)));
        assert!(matches!(
            run("pdf", false),
            Err(ConvertError::Core(
                udfora_core::CoreError::SecurityLimitExceeded(_)
            ))
        ));
        for invalid in ["--help", "../suffix", "pdf:other_filter", ""] {
            assert!(matches!(
                run(invalid, false),
                Err(ConvertError::LocalRendererUnavailable(_))
            ));
        }
    }

    #[test]
    fn path_to_file_uri_handles_turkish_spaces_hashes_and_windows_prefix() {
        let u1 = path_to_file_uri(Path::new("/tmp/Ömer Şahin #1/prof%2"));
        assert!(u1.starts_with("file:///tmp/"));
        assert!(!u1.contains(' '));
        assert!(!u1.contains('#'));
        assert!(u1.contains("%231"));
        assert!(u1.contains("%252"));
        assert!(u1.contains("%C3%96mer"));

        let u2 = path_to_file_uri(Path::new(r"\\?\C:\Users\Ömer Şahin\Temp\lo"));
        assert!(u2.starts_with("file:///C:/Users/"));
        assert!(!u2.contains("?"));
        assert!(u2.contains("%C3%96mer%20%C5%9Eahin"));
    }

    #[test]
    fn hardened_profile_is_well_formed_and_uses_the_never_value_of_each_application() {
        let doc = roxmltree::Document::parse(HARDENED_REGISTRY_XCU).unwrap();
        let value = |path_part: &str, name: &str| {
            doc.descendants()
                .filter(|n| n.tag_name().name() == "item")
                .filter(|n| n.attributes().any(|a| a.value().contains(path_part)))
                .flat_map(|n| n.children())
                .find(|n| n.attributes().any(|a| a.value() == name))
                .and_then(|n| n.first_element_child())
                .and_then(|v| v.text())
                .unwrap()
        };
        assert_eq!(value("Writer/Content/Update", "Link"), "0");
        assert_eq!(value("Calc/Content/Update", "Link"), "1");
        assert_eq!(
            value("Security/Scripting", "DisableMacrosExecution"),
            "true"
        );
        assert_eq!(value("Inet/Settings", "ooInetProxyType"), "2");
    }

    #[cfg(unix)]
    mod processes {
        use super::*;

        fn shell(script: &str, dir: &Path) -> Command {
            let mut command = Command::new("/bin/sh");
            command.arg("-c").arg(script).current_dir(dir);
            command
        }

        /// Reads the PID that a script wrote and checks whether the process still exists. A dead
        /// orphan keeps its PID until init collects it, hence the short wait.
        fn recorded_process_is_alive(dir: &Path) -> bool {
            let pid: i32 = std::fs::read_to_string(dir.join("pid"))
                .unwrap()
                .trim()
                .parse()
                .unwrap();
            let pid = rustix::process::Pid::from_raw(pid).unwrap();
            let deadline = Instant::now() + Duration::from_secs(5);
            while rustix::process::test_kill_process(pid).is_ok() {
                if Instant::now() >= deadline {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            false
        }

        const GRANDCHILD: &str = "sleep 120 & echo $! > pid;";

        #[test]
        fn a_timeout_ends_the_grandchildren_too() {
            let dir = tempfile::tempdir().unwrap();
            let started = Instant::now();
            let result = run_to_completion(
                shell(&format!("{GRANDCHILD} wait"), dir.path()),
                Duration::from_millis(500),
                None,
                None,
            );
            assert!(
                matches!(result, Err(ConvertError::LocalRendererUnavailable(m)) if m.contains("timed out"))
            );
            assert!(started.elapsed() < Duration::from_secs(20));
            assert!(!recorded_process_is_alive(dir.path()));
        }

        #[test]
        fn cancelling_ends_the_grandchildren_too() {
            let dir = tempfile::tempdir().unwrap();
            let flag = Arc::new(AtomicBool::new(false));
            let trigger = Arc::clone(&flag);
            let pid_file = dir.path().join("pid");
            let canceller = std::thread::spawn(move || {
                while std::fs::read(&pid_file).map_or(0, |b| b.len()) == 0 {
                    std::thread::sleep(Duration::from_millis(5));
                }
                trigger.store(true, Ordering::Relaxed);
            });
            let result = run_to_completion(
                shell(&format!("{GRANDCHILD} wait"), dir.path()),
                Duration::from_secs(60),
                None,
                Some(&flag),
            );
            canceller.join().unwrap();
            assert!(matches!(result, Err(ConvertError::Cancelled)));
            assert!(!recorded_process_is_alive(dir.path()));
        }

        #[test]
        fn a_launcher_that_exits_first_leaves_nothing_behind() {
            let dir = tempfile::tempdir().unwrap();
            let status = run_to_completion(
                shell(&format!("{GRANDCHILD} exit 3"), dir.path()),
                Duration::from_secs(60),
                None,
                None,
            )
            .unwrap();
            assert_eq!(status.code(), Some(3));
            assert!(!recorded_process_is_alive(dir.path()));
        }

        #[cfg(target_os = "linux")]
        #[test]
        fn filling_the_staging_directory_ends_the_run() {
            let dir = tempfile::tempdir().unwrap();
            let script = format!("truncate -s {} big; sleep 60", MAX_STAGING_BYTES + 1);
            let result = run_to_completion(
                shell(&script, dir.path()),
                Duration::from_secs(30),
                Some(dir.path()),
                None,
            );
            assert!(
                matches!(result, Err(ConvertError::LocalRendererUnavailable(m)) if m.contains("disk space"))
            );
        }

        #[cfg(target_os = "linux")]
        #[test]
        fn resource_limits_are_active_even_below_a_stricter_existing_limit() {
            let dir = tempfile::tempdir().unwrap();
            let show_limits = |command: &mut Command| {
                command
                    .args(["-c", "ulimit -c; ulimit -f; ulimit -v"])
                    .current_dir(dir.path());
                let output = command.output().unwrap();
                assert!(output.status.success());
                String::from_utf8(output.stdout).unwrap()
            };
            let limits = show_limits(&mut with_resource_limits(Path::new("/bin/sh")));
            assert_eq!(limits, "0\n1048576\n4194304\n");

            // Raising a hard limit fails; the program has to start with the stricter one.
            let mut outer = Command::new("/bin/sh");
            outer.args(["-c", "ulimit -v 2000000; exec \"$@\"", "sh"]);
            let inner = with_resource_limits(Path::new("/bin/sh"));
            outer.arg(inner.get_program()).args(inner.get_args());
            assert_eq!(show_limits(&mut outer), "0\n1048576\n2000000\n");
        }

        #[test]
        fn a_failing_renderer_leaves_no_copy_of_the_document() {
            use std::os::unix::fs::PermissionsExt;
            let dir = tempfile::tempdir().unwrap();
            let binary = dir.path().join("soffice");
            // The staged input path is the last argument; it is recorded outside the staging area.
            std::fs::write(
                &binary,
                format!(
                    "#!/bin/sh\nfor last; do :; done\necho \"$last\" > '{}/seen'\nexit 7\n",
                    dir.path().display()
                ),
            )
            .unwrap();
            std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o755)).unwrap();
            let renderer = DetectedLocalRenderer {
                kind: ExternalRendererKind::NativeBinary,
                binary,
            };
            let result = convert_with_renderer(
                &renderer,
                RendererContainment::BlockedProxy,
                b"gizli belge",
                SourceFormat::Docx,
                "pdf",
                &SecurityLimits::default(),
                None,
            );
            assert!(
                matches!(result, Err(ConvertError::LocalRendererUnavailable(m)) if m.contains('7'))
            );
            let seen = std::fs::read_to_string(dir.path().join("seen")).unwrap();
            let staged = Path::new(seen.trim().strip_prefix("file://").unwrap());
            assert!(staged.ends_with("source.docx"));
            assert!(!staged.parent().unwrap().exists());
        }

        #[test]
        fn staged_document_and_profile_are_private_from_creation() {
            use std::os::unix::fs::PermissionsExt;
            let base = tempfile::tempdir().unwrap();
            let dir = StagingDir::create(base.path()).unwrap();
            let root = dir.path().to_path_buf();
            let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&root), 0o700);
            dir.write("source.docx", b"sample").unwrap();
            dir.write("lo-profile/user/settings", b"settings").unwrap();
            for name in ["lo-profile", "lo-profile/user"] {
                assert_eq!(mode(&root.join(name)), 0o700);
            }
            for name in ["source.docx", "lo-profile/user/settings", STAGING_MARKER] {
                assert_eq!(mode(&root.join(name)), 0o600);
            }
            assert!(dir.write("source.docx", b"replacement").is_err());
            assert_eq!(std::fs::read(root.join("source.docx")).unwrap(), b"sample");
            drop(dir);
            assert!(!root.exists());
        }

        #[test]
        fn only_old_staging_directories_are_swept() {
            let base = tempfile::tempdir().unwrap();
            let make = |name: &str, age_secs: u64, managed: bool| {
                let path = base.path().join(name);
                std::fs::create_dir(&path).unwrap();
                if managed {
                    std::fs::write(path.join(STAGING_MARKER), []).unwrap();
                }
                std::fs::write(path.join("source.docx"), b"x").unwrap();
                let modified = SystemTime::now() - Duration::from_secs(age_secs);
                std::fs::File::open(&path)
                    .unwrap()
                    .set_modified(modified)
                    .unwrap();
                path
            };
            let stale = make("udfora-lo-old", 3 * 3600, true);
            let active = make("udfora-lo-new", 60, true);
            let foreign = make("someone-else", 3 * 3600, false);
            let unrelated = make("udfora-lo-personal", 3 * 3600, false);
            remove_stale_staging_dirs(base.path());
            assert!(!stale.exists());
            assert!(active.exists());
            assert!(foreign.exists());
            assert_eq!(std::fs::read(unrelated.join("source.docx")).unwrap(), b"x");
        }
    }
}
