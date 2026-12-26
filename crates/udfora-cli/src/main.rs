mod args;
mod cancel;
mod convert;
mod crash;
mod errors;
mod exit;
mod formats;
mod inspect;
mod menu;
#[cfg(any(test, windows))]
mod menu_limit;
mod output;
mod plan;

use std::ffi::OsString;
use std::process::ExitCode;

use clap::error::ErrorKind;
use udfora_core::Locale;

use crate::args::Commands;
use crate::output::Output;

fn main() -> ExitCode {
    crash::install_hook();
    let arguments: Vec<OsString> = std::env::args_os().collect();
    let out = Output {
        locale: args::resolve_locale(&arguments, |name| std::env::var(name).ok()),
        json: args::json_requested(&arguments),
    };
    let cli = match args::parse(arguments, out.locale) {
        Ok(cli) => cli,
        Err(err) => return ExitCode::from(report_usage(&err, out)),
    };
    let code = match &cli.command {
        Commands::Convert(convert_args) => convert::run(convert_args, out),
        Commands::Recommend { input } => formats::run_recommend(input, out),
        Commands::Formats => formats::run_formats(out),
        Commands::Validate { input } => inspect::run_validate(input, out),
        Commands::Inspect { input, show_xml } => inspect::run_inspect(input, *show_xml, out),
        Commands::Menu { action } => menu::run(action, out),
    };
    ExitCode::from(code)
}

fn report_usage(err: &clap::Error, out: Output) -> u8 {
    match err.kind() {
        ErrorKind::DisplayHelp | ErrorKind::DisplayVersion => {
            out.result(err.to_string().trim_end(), exit::OK)
        }
        ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand if !out.json => {
            out.note(err.to_string().trim_end());
            exit::USAGE
        }
        _ => {
            let text = match out.locale {
                Locale::Tr => args::turkish_usage_error(err),
                Locale::En => {
                    let text = err.to_string();
                    let text = text.strip_prefix("error: ").unwrap_or(&text);
                    text.trim_end().to_string()
                }
            };
            let code = out.error(&text, exit::USAGE);
            if !out.json && out.locale == Locale::Tr {
                out.note("Kullanım bilgisi için: udfora --help");
            }
            code
        }
    }
}
