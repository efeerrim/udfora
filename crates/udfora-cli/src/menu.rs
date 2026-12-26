//! `udfora menu`: right-click entries of the file manager.

use std::path::{Path, PathBuf};

use serde_json::json;
use udfora_core::Locale;
use udfora_platform::{MenuSystem, PathProblem, PlatformError, write_menu_files};

use crate::args::MenuCommand;
use crate::exit;
use crate::output::Output;

pub fn run(action: &MenuCommand, out: Output) -> u8 {
    let done = match action {
        MenuCommand::Install { program } => install(program.as_deref(), out),
        MenuCommand::Uninstall => uninstall(out),
        MenuCommand::Export {
            folder,
            system,
            program,
        } => MenuSystem::from(*system)
            .menu_files(program, out.locale)
            .and_then(|files| write_menu_files(folder, &files))
            .map(|paths| listed(&paths, "written", out)),
    };
    done.unwrap_or_else(|err| {
        let code = match err {
            PlatformError::InvalidProgramPath(_) => exit::USAGE,
            PlatformError::ForeignFile(_) => exit::OUTPUT_EXISTS,
            PlatformError::UnsupportedSystem => exit::UNSUPPORTED,
            _ => exit::ERROR,
        };
        out.error(&err.message(out.locale), code)
    })
}

fn install(program: Option<&Path>, out: Output) -> Result<u8, PlatformError> {
    let system = MenuSystem::current().ok_or(PlatformError::UnsupportedSystem)?;
    let program = match program {
        Some(path) => std::path::absolute(path)?,
        None => std::env::current_exe()?,
    };
    if !program.is_file() {
        return Err(PlatformError::InvalidProgramPath(PathProblem::NotFound));
    }
    let program = program
        .to_str()
        .ok_or(PlatformError::InvalidProgramPath(PathProblem::NotUnicode))?;
    let written = system.install_user(program, out.locale)?;
    out.note(match (system, out.locale) {
        (MenuSystem::Linux, Locale::Tr) => {
            "Komutlar eklendi. Dosyaya sağ tıklayın. GNOME Dosyalar ve Caja'da Betikler, Thunar'da Gönder, Dolphin'de Udfora menüsünü açın. Nemo'da komutlar doğrudan görünür."
        }
        (MenuSystem::Linux, Locale::En) => {
            "Commands added. Right-click a file. Choose Scripts in GNOME Files or Caja, Send To in Thunar, or Udfora in Dolphin. Nemo shows the commands directly."
        }
        (MenuSystem::MacOs, Locale::Tr) => {
            "İş akışları eklendi. Finder’da desteklenen bir dosyaya sağ tıklayın. Hızlı Eylemler veya Servisler menüsüne bakın. Görünmezse Sistem Ayarları’ndaki Finder genişletmelerini kontrol edin."
        }
        (MenuSystem::MacOs, Locale::En) => {
            "Workflows installed. Right-click a supported file in Finder and look under Quick Actions or Services. If missing, check Finder extensions in System Settings."
        }
        (MenuSystem::Windows, Locale::Tr) => {
            "Menü komutları eklendi. Windows 11'de sağ tık > Daha fazla seçenek göster altında görünür."
        }
        (MenuSystem::Windows, Locale::En) => {
            "Menu entries added. On Windows 11 they appear under right-click > Show more options."
        }
    });
    Ok(listed(&written, "written", out))
}

fn uninstall(out: Output) -> Result<u8, PlatformError> {
    let system = MenuSystem::current().ok_or(PlatformError::UnsupportedSystem)?;
    let report = system.uninstall_user()?;
    out.note(&match (report.removed.is_empty(), out.locale) {
        (true, Locale::Tr) => "Kaldırılacak menü komutu yoktu.".to_string(),
        (true, Locale::En) => "There were no menu entries to remove.".to_string(),
        (false, Locale::Tr) => "Menü komutları kaldırıldı.".to_string(),
        (false, Locale::En) => "Menu entries removed.".to_string(),
    });
    for path in &report.kept {
        out.note(&match out.locale {
            Locale::Tr => format!("Udfora'ya ait olmadığı için bırakıldı: {}", path.display()),
            Locale::En => format!("Left in place, not created by Udfora: {}", path.display()),
        });
    }
    Ok(listed(&report.removed, "removed", out))
}

fn listed(paths: &[PathBuf], key: &str, out: Output) -> u8 {
    let names: Vec<String> = paths
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    if out.json {
        return out.json(&json!({ key: names, "exit_code": exit::OK }), exit::OK);
    }
    if names.is_empty() {
        return exit::OK;
    }
    out.result(&names.join("\n"), exit::OK)
}
