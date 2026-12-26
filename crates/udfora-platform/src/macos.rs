use std::path::PathBuf;

use udfora_core::Locale;

use crate::escape::{reject_control_characters, sh_quote, xml_text};
use crate::formats::all_apple_types;
use crate::install::MenuFile;
use crate::{ContextMenuAction, Result};

const PLIST_HEADER: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
"#;

/// Automator identifies actions by UUID; fixed values keep repeated installs identical.
struct Identity {
    bundle: &'static str,
    action: &'static str,
    input: &'static str,
    output: &'static str,
}

fn identity(action: ContextMenuAction) -> Identity {
    match action {
        ContextMenuAction::ConvertToUdf => Identity {
            bundle: "io.github.udfora.menu.convert",
            action: "5B0E3C1A-7C52-4A53-9D0B-3B1B6B0F1A01",
            input: "5B0E3C1A-7C52-4A53-9D0B-3B1B6B0F1A02",
            output: "5B0E3C1A-7C52-4A53-9D0B-3B1B6B0F1A03",
        },
        ContextMenuAction::ConvertToUdfAndOpen => Identity {
            bundle: "io.github.udfora.menu.convert-open",
            action: "5B0E3C1A-7C52-4A53-9D0B-3B1B6B0F1B01",
            input: "5B0E3C1A-7C52-4A53-9D0B-3B1B6B0F1B02",
            output: "5B0E3C1A-7C52-4A53-9D0B-3B1B6B0F1B03",
        },
    }
}

/// Finder Quick Action as `(Info.plist, document.wflow)`.
///
/// The bundle holds a single "Run Shell Script" action that receives the selected files as
/// arguments. Nothing stays resident, unlike a Finder Sync extension.
pub fn generate_quick_action(
    udfora_cli_bin: &str,
    action: ContextMenuAction,
    locale: Locale,
) -> Result<(String, String)> {
    reject_control_characters(udfora_cli_bin)?;
    let id = identity(action);
    let label = xml_text(action.label(locale));
    let send_types: String = all_apple_types()
        .iter()
        .map(|t| format!("\t\t\t\t<string>{t}</string>\n"))
        .collect();
    let info = format!(
        r#"{PLIST_HEADER}<dict>
	<key>CFBundleIdentifier</key>
	<string>{bundle}</string>
	<key>CFBundleName</key>
	<string>{label}</string>
	<key>CFBundleShortVersionString</key>
	<string>1.0</string>
	<key>CFBundleVersion</key>
	<string>1</string>
	<key>NSServices</key>
	<array>
		<dict>
			<key>NSBackgroundColorName</key>
			<string>background</string>
			<key>NSIconName</key>
			<string>NSActionTemplate</string>
			<key>NSMenuItem</key>
			<dict>
				<key>default</key>
				<string>{label}</string>
			</dict>
			<key>NSMessage</key>
			<string>runWorkflowAsService</string>
			<key>NSRequiredContext</key>
			<dict>
				<key>NSApplicationIdentifier</key>
				<string>com.apple.finder</string>
			</dict>
			<key>NSSendFileTypes</key>
			<array>
{send_types}			</array>
		</dict>
	</array>
</dict>
</plist>
"#,
        bundle = id.bundle,
    );

    let script = format!(
        "exec {} {} \"$@\"",
        sh_quote(udfora_cli_bin),
        action.cli_arguments(locale)
    );
    let workflow = format!(
        r#"{PLIST_HEADER}<dict>
	<key>AMApplicationBuild</key>
	<string>523</string>
	<key>AMApplicationVersion</key>
	<string>2.10</string>
	<key>AMDocumentVersion</key>
	<string>2</string>
	<key>actions</key>
	<array>
		<dict>
			<key>action</key>
			<dict>
				<key>AMAccepts</key>
				<dict>
					<key>Container</key>
					<string>List</string>
					<key>Optional</key>
					<true/>
					<key>Types</key>
					<array>
						<string>com.apple.cocoa.string</string>
					</array>
				</dict>
				<key>AMActionVersion</key>
				<string>2.0.3</string>
				<key>AMApplication</key>
				<array>
					<string>Automator</string>
				</array>
				<key>AMParameterProperties</key>
				<dict>
					<key>COMMAND_STRING</key>
					<dict/>
					<key>CheckedForUserDefaultShell</key>
					<dict/>
					<key>inputMethod</key>
					<dict/>
					<key>shell</key>
					<dict/>
					<key>source</key>
					<dict/>
				</dict>
				<key>AMProvides</key>
				<dict>
					<key>Container</key>
					<string>List</string>
					<key>Types</key>
					<array>
						<string>com.apple.cocoa.string</string>
					</array>
				</dict>
				<key>ActionBundlePath</key>
				<string>/System/Library/Automator/Run Shell Script.action</string>
				<key>ActionName</key>
				<string>Run Shell Script</string>
				<key>ActionParameters</key>
				<dict>
					<key>COMMAND_STRING</key>
					<string>{script}</string>
					<key>CheckedForUserDefaultShell</key>
					<true/>
					<key>inputMethod</key>
					<integer>1</integer>
					<key>shell</key>
					<string>/bin/sh</string>
					<key>source</key>
					<string></string>
				</dict>
				<key>BundleIdentifier</key>
				<string>com.apple.RunShellScript</string>
				<key>CFBundleVersion</key>
				<string>2.0.3</string>
				<key>CanShowSelectedItemsWhenRun</key>
				<false/>
				<key>CanShowWhenRun</key>
				<true/>
				<key>Category</key>
				<array>
					<string>AMCategoryUtilities</string>
				</array>
				<key>Class Name</key>
				<string>RunShellScriptAction</string>
				<key>InputUUID</key>
				<string>{input}</string>
				<key>OutputUUID</key>
				<string>{output}</string>
				<key>UUID</key>
				<string>{uuid}</string>
				<key>UnlocalizedApplications</key>
				<array>
					<string>Automator</string>
				</array>
				<key>isViewVisible</key>
				<integer>1</integer>
			</dict>
			<key>isViewVisible</key>
			<integer>1</integer>
		</dict>
	</array>
	<key>connectors</key>
	<dict/>
	<key>workflowMetaData</key>
	<dict>
		<key>inputTypeIdentifier</key>
		<string>com.apple.Automator.fileSystemObject</string>
		<key>outputTypeIdentifier</key>
		<string>com.apple.Automator.nothing</string>
		<key>presentationMode</key>
		<integer>15</integer>
		<key>processesInput</key>
		<false/>
		<key>serviceApplicationBundleID</key>
		<string>com.apple.finder</string>
		<key>serviceApplicationPath</key>
		<string>/System/Library/CoreServices/Finder.app</string>
		<key>serviceInputTypeIdentifier</key>
		<string>com.apple.Automator.fileSystemObject</string>
		<key>serviceOutputTypeIdentifier</key>
		<string>com.apple.Automator.nothing</string>
		<key>serviceProcessesInput</key>
		<false/>
		<key>systemImageName</key>
		<string>NSActionTemplate</string>
		<key>useAutomaticInputType</key>
		<false/>
		<key>workflowTypeIdentifier</key>
		<string>com.apple.Automator.servicesMenu</string>
	</dict>
</dict>
</plist>
"#,
        script = xml_text(&script),
        input = id.input,
        output = id.output,
        uuid = id.action,
    );
    Ok((info, workflow))
}

fn bundle_name(action: ContextMenuAction, locale: Locale) -> String {
    format!("{}.workflow", action.label(locale))
}

/// All macOS menu files, relative to `~/Library/Services`.
pub(crate) fn menu_files(udfora_cli_bin: &str, locale: Locale) -> Result<Vec<MenuFile>> {
    let mut files = Vec::new();
    for action in ContextMenuAction::ALL {
        let contents = PathBuf::from(bundle_name(action, locale)).join("Contents");
        let (info, workflow) = generate_quick_action(udfora_cli_bin, action, locale)?;
        files.push(MenuFile::new(contents.join("Info.plist"), info, false));
        files.push(MenuFile::new(
            contents.join("document.wflow"),
            workflow,
            false,
        ));
    }
    Ok(files)
}

/// Identify each component independently. A user can store other files in a workflow.
pub(crate) fn known_bundles() -> Vec<(PathBuf, PathBuf)> {
    let mut bundles = Vec::new();
    for action in ContextMenuAction::ALL {
        for locale in [Locale::Tr, Locale::En] {
            let bundle = PathBuf::from(bundle_name(action, locale));
            for name in ["Contents/Info.plist", "Contents/document.wflow"] {
                let path = bundle.join(name);
                bundles.push((path.clone(), path));
            }
        }
    }
    bundles
}

pub(crate) fn owns_export(bytes: &[u8]) -> bool {
    let Ok(xml) = std::str::from_utf8(bytes) else {
        return false;
    };
    if !xml.starts_with(PLIST_HEADER) {
        return false;
    }
    // Automator preserves UUIDs when users customize an action. Compare the entire
    // template, allowing the executable location and known version/codec changes.
    let stable_info = |text: &str| {
        text.replace("\t<key>CFBundleVersion</key>\n\t<string>1</string>\n", "")
            .replace("\t\t\t\t<string>public.heic</string>\n", "")
            .replace("\t\t\t\t<string>public.heif</string>\n", "")
    };
    let info = stable_info(xml);
    for action in ContextMenuAction::ALL {
        for locale in [Locale::Tr, Locale::En] {
            let Ok((expected, script)) = generate_quick_action("udfora", action, locale) else {
                continue;
            };
            if stable_info(&expected) == info {
                return true;
            }
            let Some((before, after)) = script.split_once("'udfora'") else {
                continue;
            };
            if let Some(path) = xml
                .strip_prefix(before)
                .and_then(|v| v.strip_suffix(after))
                .and_then(|v| v.strip_prefix('\''))
                .and_then(|v| v.strip_suffix('\''))
                && !path.is_empty()
                && !path
                    .replace("'\\''", "")
                    .contains(['\'', '<', '>', '\n', '\r'])
            {
                return true;
            }
        }
    }
    false
}
