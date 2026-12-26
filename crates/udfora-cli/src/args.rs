//! Command-line definition. English lives in the doc comments, Turkish in [`turkish_help`]; a test
//! fails when an option exists in only one language.

use std::ffi::OsString;
use std::path::PathBuf;

use clap::error::{ContextKind, ErrorKind};
use clap::{
    Arg, ArgAction, Args, Command, CommandFactory, FromArgMatches, Parser, Subcommand, ValueEnum,
};
use udfora_core::Locale;
use udfora_platform::MenuSystem;

use crate::exit;
use crate::output::printable;

pub const DPI_RANGE: std::ops::RangeInclusive<i64> = 72..=300;
pub const JOBS_RANGE: std::ops::RangeInclusive<i64> = 1..=16;

#[derive(Debug, Parser)]
#[command(
    name = "udfora",
    version,
    about = "Converts documents to the UYAP UDF format on this computer and checks UDF files. Nothing is uploaded.",
    disable_help_subcommand = true
)]
pub struct Cli {
    /// Language of messages: tr or en. Default: UDFORA_LANG, then the system language, then Turkish.
    #[arg(long, global = true, value_enum, value_name = "LANGUAGE")]
    pub lang: Option<CliLang>,

    /// Print the result as one JSON document on standard output.
    #[arg(long, global = true)]
    pub json: bool,

    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum CliLang {
    Tr,
    En,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum CliMode {
    Editable,
    Visual,
    Auto,
}

impl CliMode {
    pub fn code(self) -> &'static str {
        match self {
            Self::Editable => "editable",
            Self::Visual => "visual",
            Self::Auto => "auto",
        }
    }
}

#[derive(Debug, Subcommand)]
pub enum Commands {
    /// Convert documents, or folders of documents, to .udf files.
    Convert(ConvertArgs),

    /// Show which conversion mode suits a document and why, without converting it.
    Recommend {
        /// Document to examine.
        #[arg(value_name = "FILE")]
        input: PathBuf,
    },

    /// List the supported file types, their modes and what is available on this computer.
    Formats,

    /// Check the archive, XML, text offsets, tables, images and page limits of a .udf file.
    Validate {
        /// The .udf file to check.
        #[arg(value_name = "FILE")]
        input: PathBuf,
    },

    /// Show the contents of the archive, page layout and structure of a .udf file.
    Inspect {
        /// The .udf file to examine.
        #[arg(value_name = "FILE")]
        input: PathBuf,

        /// Also print content.xml. The output then contains the full text of the document.
        #[arg(long)]
        show_xml: bool,
    },

    /// Add "Convert to UDF" to the right-click menu of the file manager, or remove it.
    Menu {
        #[command(subcommand)]
        action: MenuCommand,
    },
}

#[derive(Debug, Args)]
pub struct ConvertArgs {
    /// Documents or folders. Several can be given; a failed file does not stop the others.
    #[arg(required = true, value_name = "FILE_OR_FOLDER")]
    pub inputs: Vec<PathBuf>,

    /// Name of the output file; only for a single document. Default: next to the source, with the extension .udf.
    #[arg(short, long, value_name = "FILE", conflicts_with = "output_dir")]
    pub output: Option<PathBuf>,

    /// Folder for the output files; created when missing. Subfolders are kept.
    #[arg(long, value_name = "FOLDER")]
    pub output_dir: Option<PathBuf>,

    /// auto chooses a mode and explains why. editable keeps text and tables editable. visual uses page images and loses text editing and search.
    #[arg(short, long, value_enum, value_name = "MODE", default_value_t = CliMode::Auto)]
    pub mode: CliMode,

    /// Also search the subfolders of the given folders.
    #[arg(short, long)]
    pub recursive: bool,

    /// Number of documents converted at the same time, 1 to 16. More need more memory.
    #[arg(short, long, value_name = "N", default_value_t = 2, value_parser = clap::value_parser!(u16).range(JOBS_RANGE))]
    pub jobs: u16,

    /// Replace existing output files. The source document is never replaced.
    #[arg(long)]
    pub force: bool,

    /// With an explicit mode, save a review copy if content is missing. Auto never writes an incomplete file. Structure and security errors always block saving.
    #[arg(long)]
    pub allow_degraded: bool,

    /// Open the results with the default program, at most 5. Files that failed a check are not opened.
    #[arg(long)]
    pub open: bool,

    /// Exact PDF page resolution in visual mode, 72 to 300 DPI. By default Udfora starts at 150 DPI and may lower the resolution for long documents.
    #[arg(long, value_name = "DPI", value_parser = clap::value_parser!(u16).range(DPI_RANGE))]
    pub dpi: Option<u16>,

    /// Show the result as a desktop notification (used by the right-click menu).
    #[arg(long)]
    pub notify: bool,
}

#[derive(Debug, Subcommand)]
pub enum MenuCommand {
    /// Add the menu entries for the current user. Repeating it is safe.
    Install {
        /// Path of the udfora program the menu should start. Default: this program.
        #[arg(long, value_name = "FILE")]
        program: Option<PathBuf>,
    },

    /// Remove the menu entries of the current user.
    Uninstall,

    /// Write the menu files to a folder without installing them, for packagers.
    Export {
        /// Folder to write to.
        #[arg(value_name = "FOLDER")]
        folder: PathBuf,

        /// System the files are for.
        #[arg(long, value_enum, value_name = "SYSTEM")]
        system: CliSystem,

        /// Path of the udfora program on the target computer.
        #[arg(long, value_name = "FILE")]
        program: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum CliSystem {
    Linux,
    Macos,
    Windows,
}

impl From<CliSystem> for MenuSystem {
    fn from(value: CliSystem) -> Self {
        match value {
            CliSystem::Linux => Self::Linux,
            CliSystem::Macos => Self::MacOs,
            CliSystem::Windows => Self::Windows,
        }
    }
}

/// Finds the message language before parsing, because help and usage errors need it too.
pub fn resolve_locale(args: &[OsString], variable: impl Fn(&str) -> Option<String>) -> Locale {
    let mut options = args
        .iter()
        .skip(1)
        .map(|a| a.to_string_lossy())
        .take_while(|a| a != "--");
    while let Some(option) = options.next() {
        let value = if option == "--lang" {
            options.next().map(|v| v.into_owned())
        } else {
            option.strip_prefix("--lang=").map(str::to_string)
        };
        if let Some(locale) = value.as_deref().and_then(Locale::parse) {
            return locale;
        }
    }
    if let Some(locale) = variable("UDFORA_LANG").as_deref().and_then(Locale::parse) {
        return locale;
    }
    let system = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .filter_map(variable)
        .find(|v| !v.is_empty())
        .unwrap_or_default();
    let language = system
        .split(['_', '.', '-', '@'])
        .next()
        .unwrap_or_default();
    match language {
        // "C" and "POSIX" say nothing about the person at the keyboard.
        "" | "C" | "POSIX" => Locale::default(),
        "tr" => Locale::Tr,
        _ => Locale::En,
    }
}

pub fn json_requested(args: &[OsString]) -> bool {
    args.iter()
        .skip(1)
        .take_while(|a| *a != "--")
        .any(|a| a == "--json")
}

pub fn parse(args: Vec<OsString>, locale: Locale) -> Result<Cli, clap::Error> {
    let matches = command(locale).try_get_matches_from(args)?;
    Cli::from_arg_matches(&matches)
}

pub fn command(locale: Locale) -> Command {
    let command = Cli::command()
        .after_help(exit::help_section(locale))
        .mut_subcommand("convert", |c| c.after_help(exit::help_section(locale)));
    match locale {
        Locale::En => command,
        Locale::Tr => in_turkish(command, "udfora"),
    }
}

const TURKISH_TEMPLATE: &str = "{about}\n\nKullanım: {usage}\n\n{all-args}{after-help}";

fn in_turkish(command: Command, path: &str) -> Command {
    let mut command = command
        .help_template(TURKISH_TEMPLATE)
        .subcommand_help_heading("Komutlar")
        .disable_help_flag(true)
        .mut_args(|arg| {
            let help = turkish_help(path, arg.get_id().as_str());
            let heading = if arg.is_positional() {
                "Girdiler"
            } else {
                "Seçenekler"
            };
            // The Turkish text names defaults and choices itself; clap's own labels are English.
            let takes_value = arg.get_action().takes_values();
            let arg = arg
                .help_heading(heading)
                .hide_default_value(takes_value)
                .hide_possible_values(takes_value);
            let arg = match turkish_value_name(&arg) {
                Some(name) => arg.value_name(name),
                None => arg,
            };
            match help {
                Some(help) => arg.help(help),
                None => arg,
            }
        })
        .arg(
            Arg::new("help")
                .short('h')
                .long("help")
                .action(ArgAction::Help)
                .help_heading("Seçenekler")
                .help("Bu yardımı gösterir."),
        );
    if path == "udfora" {
        command = command.disable_version_flag(true).arg(
            Arg::new("version")
                .short('V')
                .long("version")
                .action(ArgAction::Version)
                .help_heading("Seçenekler")
                .help("Sürüm numarasını gösterir."),
        );
    }
    if let Some((about, usage)) = turkish_command(path) {
        command = command.about(about).override_usage(usage);
    }
    command.mut_subcommands(|sub| {
        let sub_path = format!("{path} {}", sub.get_name());
        in_turkish(sub, &sub_path)
    })
}

fn turkish_value_name(arg: &Arg) -> Option<&'static str> {
    let english = arg.get_value_names()?.first()?;
    Some(match english.as_str() {
        "FILE" => "DOSYA",
        "FOLDER" => "KLASÖR",
        "FILE_OR_FOLDER" => "DOSYA_VEYA_KLASÖR",
        "LANGUAGE" => "DİL",
        "MODE" => "MOD",
        "SYSTEM" => "SİSTEM",
        _ => return None,
    })
}

fn turkish_command(path: &str) -> Option<(&'static str, &'static str)> {
    Some(match path {
        "udfora" => (
            "Belgeleri bu bilgisayarda UYAP'ın UDF biçimine dönüştürür ve UDF dosyalarını denetler. Hiçbir belge internete gönderilmez.",
            "udfora [SEÇENEKLER] <KOMUT>",
        ),
        "udfora convert" => (
            "Belgeleri veya klasörlerdeki belgeleri .udf dosyasına dönüştürür.",
            "udfora convert [SEÇENEKLER] <DOSYA_VEYA_KLASÖR>...",
        ),
        "udfora recommend" => (
            "Dönüştürmeden, belge için hangi modun uygun olduğunu ve nedenini gösterir.",
            "udfora recommend [SEÇENEKLER] <DOSYA>",
        ),
        "udfora formats" => (
            "Desteklenen dosya türlerini, modlarını ve bu bilgisayarda nelerin kullanılabildiğini listeler.",
            "udfora formats [SEÇENEKLER]",
        ),
        "udfora validate" => (
            "Bir .udf dosyasının arşivini, XML'ini, metin konumlarını, tablolarını, görsellerini ve sayfa sınırlarını denetler.",
            "udfora validate [SEÇENEKLER] <DOSYA>",
        ),
        "udfora inspect" => (
            "Bir .udf dosyasının arşiv içeriğini, sayfa düzenini ve yapısını gösterir.",
            "udfora inspect [SEÇENEKLER] <DOSYA>",
        ),
        "udfora menu" => (
            "Dosya yöneticisinin sağ tık menüsüne \"UDF'ye dönüştür\" komutunu ekler veya kaldırır.",
            "udfora menu [SEÇENEKLER] <KOMUT>",
        ),
        "udfora menu install" => (
            "Menü komutlarını geçerli kullanıcı için ekler. Yinelenmesinde sakınca yoktur.",
            "udfora menu install [SEÇENEKLER]",
        ),
        "udfora menu uninstall" => (
            "Geçerli kullanıcının menü komutlarını kaldırır.",
            "udfora menu uninstall [SEÇENEKLER]",
        ),
        "udfora menu export" => (
            "Menü dosyalarını kurmadan bir klasöre yazar; paket hazırlayanlar içindir.",
            "udfora menu export --system <SİSTEM> --program <DOSYA> <KLASÖR>",
        ),
        _ => return None,
    })
}

fn turkish_help(path: &str, arg: &str) -> Option<&'static str> {
    Some(match (path, arg) {
        ("udfora", "lang") => {
            "İletilerin dili: tr veya en. Varsayılan: UDFORA_LANG, yoksa sistem dili, o da yoksa Türkçe."
        }
        ("udfora", "json") => "Sonucu standart çıktıya tek bir JSON belgesi olarak yazar.",
        ("udfora convert", "inputs") => {
            "Belgeler veya klasörler. Birden çok verilebilir; başarısız olan dosya ötekileri durdurmaz."
        }
        ("udfora convert", "output") => {
            "Çıktı dosyasının adı; yalnızca tek belge için. Varsayılan: kaynağın yanında, .udf uzantısıyla."
        }
        ("udfora convert", "output_dir") => {
            "Çıktıların yazılacağı klasör; yoksa oluşturulur. Alt klasör düzeni korunur."
        }
        ("udfora convert", "mode") => {
            "Varsayılan auto modu seçim yapar ve nedenini açıklar. editable metin ve tabloları düzenlenebilir tutar. visual sayfa görüntülerini saklar, metin düzenlenemez ve aranamaz."
        }
        ("udfora convert", "recursive") => "Verilen klasörlerin alt klasörlerinde de arar.",
        ("udfora convert", "jobs") => {
            "Aynı anda dönüştürülecek belge sayısı, 1-16. Sayı arttıkça bellek kullanımı artar. Varsayılan: 2."
        }
        ("udfora convert", "force") => {
            "Var olan çıktı dosyalarını değiştirir. Kaynak belge hiçbir zaman değiştirilmez."
        }
        ("udfora convert", "allow_degraded") => {
            "Modu elle seçtiğinizde eksik içeriği incelemek için bir kopya yazar. Otomatik mod eksik dosya yazmaz. Yapı ve güvenlik hataları her zaman yazmayı engeller."
        }
        ("udfora convert", "open") => {
            "Sonuçları varsayılan programla açar, en çok 5 tane. Denetimden geçmeyen dosyalar açılmaz."
        }
        ("udfora convert", "dpi") => {
            "Görsel modda PDF sayfaları için kesin çözünürlük, 72-300 DPI. Varsayılan 150 DPI. Uzun belgelerde çözünürlük azaltılabilir."
        }
        ("udfora convert", "notify") => {
            "Sonucu masaüstü bildirimiyle gösterir (sağ tık menüsü kullanır)."
        }
        ("udfora recommend", "input") => "İncelenecek belge.",
        ("udfora validate", "input") => "Denetlenecek .udf dosyası.",
        ("udfora inspect", "input") => "İncelenecek .udf dosyası.",
        ("udfora inspect", "show_xml") => {
            "content.xml'i de yazar. Çıktı bu durumda belgenin tam metnini içerir."
        }
        ("udfora menu install", "program") => {
            "Menünün çalıştıracağı udfora programının yolu. Varsayılan: bu program."
        }
        ("udfora menu export", "folder") => "Dosyaların yazılacağı klasör.",
        ("udfora menu export", "system") => {
            "Dosyaların hazırlanacağı sistem: linux, macos veya windows."
        }
        ("udfora menu export", "program") => "Hedef bilgisayardaki udfora programının yolu.",
        _ => return None,
    })
}

/// Turkish wording for the parser's errors, which exist only in English.
pub fn turkish_usage_error(err: &clap::Error) -> String {
    let context = |kind: ContextKind| {
        err.get(kind)
            .map(|value| printable(&value.to_string()))
            .filter(|text| !text.is_empty())
    };
    let arg = context(ContextKind::InvalidArg).unwrap_or_default();
    let mut text = match err.kind() {
        ErrorKind::UnknownArgument => format!("bilinmeyen seçenek: {arg}"),
        ErrorKind::InvalidSubcommand => format!(
            "bilinmeyen komut: {}",
            context(ContextKind::InvalidSubcommand).unwrap_or_default()
        ),
        ErrorKind::InvalidValue | ErrorKind::ValueValidation => {
            match context(ContextKind::InvalidValue) {
                Some(value) => format!("{arg} için geçersiz değer: {value}"),
                None => format!("{arg} bir değer ister"),
            }
        }
        ErrorKind::MissingRequiredArgument => format!("eksik bilgi: {arg}"),
        ErrorKind::ArgumentConflict => match context(ContextKind::PriorArg) {
            Some(prior) if prior != arg => format!("{arg} ile {prior} birlikte kullanılamaz"),
            _ => format!("{arg} birden çok kez verilemez"),
        },
        _ => "komut satırı anlaşılamadı".to_string(),
    };
    if arg.starts_with("--dpi") {
        text.push_str(&format!(
            " ({}-{} olmalı)",
            DPI_RANGE.start(),
            DPI_RANGE.end()
        ));
    } else if arg.starts_with("--jobs") {
        text.push_str(&format!(
            " ({}-{} olmalı)",
            JOBS_RANGE.start(),
            JOBS_RANGE.end()
        ));
    }
    if let Some(values) = context(ContextKind::ValidValue) {
        text.push_str(&format!(". Geçerli değerler: {values}"));
    }
    let suggestion = [
        ContextKind::SuggestedArg,
        ContextKind::SuggestedSubcommand,
        ContextKind::SuggestedValue,
    ]
    .into_iter()
    .find_map(context);
    if let Some(suggestion) = suggestion {
        text.push_str(&format!(". Şunu mu demek istediniz: {suggestion}"));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<OsString> {
        list.iter().map(OsString::from).collect()
    }

    #[test]
    fn definition_is_consistent_in_both_languages() {
        for locale in [Locale::Tr, Locale::En] {
            command(locale).debug_assert();
        }
    }

    #[test]
    fn every_command_and_option_is_explained_in_turkish() {
        fn check(command: &Command, path: &str) {
            assert!(turkish_command(path).is_some(), "{path}");
            for arg in command.get_arguments() {
                let id = arg.get_id().as_str();
                assert!(turkish_help(path, id).is_some(), "{path} {id}");
            }
            for sub in command.get_subcommands() {
                check(sub, &format!("{path} {}", sub.get_name()));
            }
        }
        check(&Cli::command(), "udfora");

        for path in [vec![], vec!["convert"], vec!["menu", "export"]] {
            let mut list = vec!["udfora"];
            list.extend(&path);
            list.push("--help");
            let help = parse(args(&list), Locale::Tr).unwrap_err().to_string();
            for english in [
                "Usage",
                "Options",
                "Commands",
                "Arguments",
                "Print",
                "default:",
            ] {
                assert!(!help.contains(english), "{english} in {help}");
            }
        }
    }

    #[test]
    fn language_comes_from_option_then_variable_then_system() {
        let resolve = |list: &[&str], vars: &[(&str, &str)]| {
            resolve_locale(&args(list), |name| {
                let found = vars.iter().find(|(key, _)| *key == name);
                found.map(|(_, value)| value.to_string())
            })
        };
        let german = [("LANG", "de_DE.UTF-8")];
        assert_eq!(resolve(&["udfora", "--lang", "tr"], &german), Locale::Tr);
        assert_eq!(resolve(&["udfora", "--lang=en"], &[]), Locale::En);
        assert_eq!(resolve(&["udfora", "--", "--lang=en"], &[]), Locale::Tr);
        assert_eq!(resolve(&["udfora"], &german), Locale::En);
        assert_eq!(resolve(&["udfora"], &[("LANG", "tr_TR.UTF-8")]), Locale::Tr);
        assert_eq!(resolve(&["udfora"], &[("LANG", "C.UTF-8")]), Locale::Tr);
        assert_eq!(resolve(&["udfora"], &[]), Locale::Tr);
        let mixed = [("UDFORA_LANG", "en"), ("LC_ALL", "tr_TR.UTF-8")];
        assert_eq!(resolve(&["udfora"], &mixed), Locale::En);
        // "trv" (Taroko) must not be mistaken for Turkish.
        assert_eq!(resolve(&["udfora"], &[("LANG", "trv_TW")]), Locale::En);
    }

    #[test]
    fn dpi_is_refused_outside_the_supported_range() {
        for (value, accepted) in [("71", false), ("72", true), ("300", true), ("301", false)] {
            let parsed = parse(
                args(&["udfora", "convert", "a.pdf", "--dpi", value]),
                Locale::Tr,
            );
            assert_eq!(parsed.is_ok(), accepted, "{value}");
            if let Err(err) = parsed {
                assert_eq!(err.exit_code(), 2);
                assert!(turkish_usage_error(&err).contains("72-300"));
            }
        }
    }
}
