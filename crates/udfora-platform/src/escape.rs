//! Quoting for every place a program path is written into a menu file.

use crate::{PathProblem, PlatformError, Result};

/// Control characters (line breaks above all) could add keys to a menu file, so they are refused
/// instead of being stripped: a stripped path would silently point at another program.
pub fn reject_control_characters(path: &str) -> Result<()> {
    if path.is_empty() {
        return Err(PlatformError::InvalidProgramPath(PathProblem::NotFound));
    }
    if path.chars().any(char::is_control) {
        return Err(PlatformError::InvalidProgramPath(
            PathProblem::ControlCharacter,
        ));
    }
    Ok(())
}

/// Quotes one argument for a POSIX shell.
pub fn sh_quote(arg: &str) -> String {
    format!("'{}'", arg.replace('\'', "'\\''"))
}

/// Double-quotes one argument and escapes the four characters the Desktop Entry `Exec` rules and
/// `g_shell_parse_argv` treat as special. Nemo 6 also accepts `%%` but stops processing
/// the rest of the line (including the selection) on an unknown percent token.
pub fn desktop_exec_argument(arg: &str) -> String {
    let mut out = String::with_capacity(arg.len() + 2);
    out.push('"');
    for ch in arg.chars() {
        match ch {
            '\\' | '"' | '`' | '$' => {
                out.push('\\');
                out.push(ch);
            }
            '%' => out.push_str("%%"),
            other => out.push(other),
        }
    }
    out.push('"');
    // Key files unescape backslashes before Exec argument parsing.
    out.replace('\\', "\\\\")
}

/// GIO and Dolphin check the executable before expanding %% in its arguments.
/// For these installations use env's directory option and keep the selection
/// as separate absolute arguments. Never let env interpret a program as NAME=value.
pub fn desktop_exec_program(path: &str) -> String {
    if path.contains('%')
        && let Some((dir, name)) = path.rsplit_once('/')
        && !name.is_empty()
        && !name.contains('=')
    {
        let parent = desktop_exec_argument(if dir.is_empty() { "/" } else { dir });
        let program = desktop_exec_argument(&format!("./{name}"));
        return format!("/usr/bin/env -C {parent} {program}");
    }
    desktop_exec_argument(path)
}

/// Text content of an XML element or attribute.
pub fn xml_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            other => out.push(other),
        }
    }
    out
}

/// String value inside a `.reg` file.
pub fn reg_string(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}
