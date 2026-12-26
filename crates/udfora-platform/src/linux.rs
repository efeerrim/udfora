use std::path::{Path, PathBuf};

use udfora_core::Locale;

use crate::escape::{
    desktop_exec_argument, desktop_exec_program, reject_control_characters, sh_quote,
};
use crate::formats::{all_extensions, all_mime_types};
use crate::install::MenuFile;
use crate::{ContextMenuAction, PlatformError, Result};

const KDE_FILE: &str = "kio/servicemenus/udfora.desktop";
const NEMO_DIR: &str = "nemo/actions";
const NAUTILUS_DIR: &str = "nautilus/scripts";
const THUNAR_DIR: &str = "Thunar/sendto";
const CAJA_DIR: &str = "caja/scripts";

fn list(items: &[&str]) -> String {
    items.iter().map(|item| format!("{item};")).collect()
}

fn icon(action: ContextMenuAction) -> &'static str {
    match action {
        ContextMenuAction::ConvertToUdf => "document-export",
        ContextMenuAction::ConvertToUdfAndOpen => "document-open",
    }
}

/// KDE Dolphin service menu. `%F` hands over the whole selection in one call, so the CLI can go
/// on after a failed file and report once.
pub fn generate_kde_servicemenu(udfora_cli_bin: &str, locale: Locale) -> Result<String> {
    reject_control_characters(udfora_cli_bin)?;
    let bin = desktop_exec_program(udfora_cli_bin);
    let mut out = format!(
        "[Desktop Entry]\n\
         Type=Service\n\
         X-KDE-Protocol=file\n\
         MimeType={mime}\n\
         Actions=ConvertToUdf;ConvertToUdfAndOpen;\n\
         X-KDE-Submenu=Udfora\n",
        mime = list(&all_mime_types()),
    );
    for action in ContextMenuAction::ALL {
        out.push_str(&format!(
            "\n[Desktop Action {action:?}]\n\
             Name={en}\n\
             Name[tr]={tr}\n\
             Icon={icon}\n\
             Exec={bin} {args} %F\n",
            en = action.label(Locale::En),
            tr = action.label(Locale::Tr),
            icon = icon(action),
            args = action.cli_arguments(locale),
        ));
    }
    Ok(out)
}

/// Cinnamon Nemo actions as `(file name, contents)`.
pub fn generate_nemo_actions(
    udfora_cli_bin: &str,
    locale: Locale,
) -> Result<Vec<(String, String)>> {
    reject_control_characters(udfora_cli_bin)?;
    let bin = desktop_exec_argument(udfora_cli_bin);
    Ok(ContextMenuAction::ALL
        .into_iter()
        .map(|action| {
            let contents = format!(
                "[Nemo Action]\n\
                 Name={en}\n\
                 Name[tr]={tr}\n\
                 Comment=Convert on this computer to the UYAP UDF format with Udfora\n\
                 Comment[tr]=Udfora ile bu bilgisayarda UYAP UDF biçimine dönüştür\n\
                 Icon-Name={icon}\n\
                 Exec={bin} {args} %F\n\
                 Quote=double\n\
                 Selection=notnone\n\
                 Extensions={extensions}\n",
                en = action.label(Locale::En),
                tr = action.label(Locale::Tr),
                icon = icon(action),
                args = action.cli_arguments(locale),
                extensions = list(&all_extensions()),
            );
            (nemo_file_name(action).to_string(), contents)
        })
        .collect())
}

fn nemo_file_name(action: ContextMenuAction) -> &'static str {
    match action {
        ContextMenuAction::ConvertToUdf => "udfora-convert.nemo_action",
        ContextMenuAction::ConvertToUdfAndOpen => "udfora-convert-open.nemo_action",
    }
}

/// GNOME Files (Nautilus) scripts as `(file name, contents)`. Nautilus shows the file name as the
/// menu label, so it is written in the chosen language.
pub fn generate_nautilus_scripts(
    udfora_cli_bin: &str,
    locale: Locale,
) -> Result<Vec<(String, String)>> {
    reject_control_characters(udfora_cli_bin)?;
    let bin = sh_quote(udfora_cli_bin);
    Ok(ContextMenuAction::ALL
        .into_iter()
        .map(|action| {
            let contents = format!(
                "{selection}exec {bin} {args} \"$@\"\n",
                selection = include_str!("../../../packaging/linux/selected-files.sh"),
                args = action.cli_arguments(locale),
            );
            (action.label(locale).to_string(), contents)
        })
        .collect())
}

fn thunar_name(action: ContextMenuAction) -> &'static str {
    match action {
        ContextMenuAction::ConvertToUdf => "udfora-convert.desktop",
        ContextMenuAction::ConvertToUdfAndOpen => "udfora-convert-open.desktop",
    }
}

/// Thunar reads Send To descriptors without modifying its shared uca.xml preferences.
fn thunar_entry(program: &str, action: ContextMenuAction, locale: Locale) -> MenuFile {
    MenuFile::new(
        PathBuf::from(THUNAR_DIR).join(thunar_name(action)),
        format!(
            "[Desktop Entry]\n\
             Type=Application\n\
             X-Udfora-Action=true\n\
             Name={en}\n\
             Name[tr]={tr}\n\
             Icon={icon}\n\
             Exec={bin} {args} %F\n\
             Terminal=false\n\
             MimeType={mime}\n",
            en = action.label(Locale::En),
            tr = action.label(Locale::Tr),
            icon = icon(action),
            bin = desktop_exec_program(program),
            args = action.cli_arguments(locale),
            mime = list(&all_mime_types()),
        ),
        false,
    )
}

pub(crate) fn config_root() -> Result<PathBuf> {
    let variable = |key| {
        std::env::var_os(key)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    variable("XDG_CONFIG_HOME")
        .or_else(|| variable("HOME").map(|p| p.join(".config")))
        .ok_or(PlatformError::UnsupportedSystem)
}

pub(crate) fn in_config_root(relative: &Path) -> bool {
    relative.starts_with(CAJA_DIR)
}

/// The exported tree is relative to XDG_DATA_HOME except for Caja, which uses XDG_CONFIG_HOME.
pub(crate) fn menu_files(udfora_cli_bin: &str, locale: Locale) -> Result<Vec<MenuFile>> {
    // Since KDE Frameworks 5.85 a service menu in the user's home is ignored unless it is
    // executable.
    let mut files = vec![MenuFile::new(
        KDE_FILE,
        generate_kde_servicemenu(udfora_cli_bin, locale)?,
        true,
    )];
    for (name, contents) in generate_nemo_actions(udfora_cli_bin, locale)? {
        files.push(MenuFile::new(
            PathBuf::from(NEMO_DIR).join(name),
            contents,
            false,
        ));
    }
    for (name, contents) in generate_nautilus_scripts(udfora_cli_bin, locale)? {
        for dir in [NAUTILUS_DIR, CAJA_DIR] {
            files.push(MenuFile::new(
                PathBuf::from(dir).join(&name),
                &*contents,
                true,
            ));
        }
    }
    for action in ContextMenuAction::ALL {
        files.push(thunar_entry(udfora_cli_bin, action, locale));
    }
    Ok(files)
}

/// Every path any Udfora version or language may have installed.
pub(crate) fn known_paths() -> Vec<PathBuf> {
    let mut paths = vec![PathBuf::from(KDE_FILE)];
    for action in ContextMenuAction::ALL {
        paths.push(PathBuf::from(THUNAR_DIR).join(thunar_name(action)));
        for locale in [Locale::Tr, Locale::En] {
            for dir in [NAUTILUS_DIR, CAJA_DIR] {
                paths.push(PathBuf::from(dir).join(action.label(locale)));
            }
        }
    }
    // Nemo monitors the actions directory. Do not interleave its two
    // removals with work in four unrelated file managers.
    for action in ContextMenuAction::ALL {
        paths.push(PathBuf::from(NEMO_DIR).join(nemo_file_name(action)));
    }
    paths
}
