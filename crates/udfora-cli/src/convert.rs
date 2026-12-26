//! `udfora convert`: runs the planned conversions and reports them.

use std::io::{self, IsTerminal};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use udfora_convert::{
    ConversionOptions, ConversionRecommendation, ConversionResult, ConvertError,
    convert_bytes_with_hint, convert_file, convert_file_auto, recommend_conversion_with_options,
};
use udfora_core::io_safe::read_file_bounded;
use udfora_core::{ConversionMode, Diagnostic, DiagnosticSeverity, Locale, OverwritePolicy};
use udfora_platform::{notify, notify_result, open_verified_udf, udf_digest};

use crate::args::{CliMode, ConvertArgs};
use crate::cancel;
use crate::crash;
use crate::errors::{Explanation, explain, explain_io};
use crate::exit;
use crate::formats::recommendation_lines;
use crate::inspect::visual_line;
use crate::output::{Output, diagnostic_lines, file_label, pick};
use crate::plan::{Plan, PlanError, PlannedFile, plan};

/// Deeply nested documents need more stack than the 1 MiB a Windows main thread has.
const WORKER_STACK_BYTES: usize = 16 * 1024 * 1024;
const MAX_OPENED_FILES: usize = 5;

/// The OS can accept a handoff without the viewer actually loading the file.
#[derive(Default)]
struct OpenReport {
    dispatched: usize,
    failed: usize,
    changed: usize,
    skipped: usize,
}

/// What stays in memory after a file is done; the document and archive are dropped at once.
enum FileReport {
    Converted {
        output: PathBuf,
        digest: [u8; 32],
        mode: ConversionMode,
        degraded: bool,
        check_layout: bool,
        check_print_edges: bool,
        lines: Vec<String>,
        json: Value,
    },
    Failed {
        code: u8,
        explanation: Explanation,
        /// The errors behind a validation failure.
        diagnostics: Vec<Diagnostic>,
    },
}

impl FileReport {
    fn failed(err: &ConvertError, locale: Locale) -> Self {
        Self::Failed {
            code: exit::for_convert_error(err),
            explanation: explain(err, locale),
            diagnostics: Vec::new(),
        }
    }

    fn code(&self) -> u8 {
        match self {
            Self::Converted {
                degraded: false, ..
            } => exit::OK,
            Self::Converted { degraded: true, .. } => exit::VALIDATION,
            Self::Failed { code, .. } => *code,
        }
    }
}

struct Session<'a> {
    args: &'a ConvertArgs,
    options: ConversionOptions,
    cancel: Arc<AtomicBool>,
    out: Output,
}

pub fn run(args: &ConvertArgs, out: Output) -> u8 {
    let plan = match plan(
        &args.inputs,
        args.output.as_deref(),
        args.output_dir.as_deref(),
        args.recursive,
    ) {
        Ok(plan) => plan,
        Err(err) => {
            let message = plan_error_text(err, out.locale);
            return early_error(args, out, &message, exit::USAGE);
        }
    };
    let cancel = cancel::install_handler(out);
    let session = Session {
        args,
        options: ConversionOptions {
            mode: match args.mode {
                CliMode::Visual => ConversionMode::VisualPreservation,
                CliMode::Editable | CliMode::Auto => ConversionMode::Editable,
            },
            overwrite: if args.force {
                OverwritePolicy::Allow
            } else {
                OverwritePolicy::Forbid
            },
            visual_dpi: args.dpi.unwrap_or(ConversionOptions::default().visual_dpi),
            adaptive_visual_dpi: args.dpi.is_none(),
            allow_degraded: args.allow_degraded,
            cancel: Some(Arc::clone(&cancel)),
            ..ConversionOptions::default()
        },
        cancel,
        out,
    };
    if args.dpi.is_some() && args.mode == CliMode::Editable {
        out.note(pick(
            out.locale,
            "Not: --dpi yalnızca görsel modda etkilidir; düzenlenebilir modda yok sayılır.",
            "Note: --dpi only affects visual mode and is ignored in editable mode.",
        ));
    }

    if let ([only], false, false) = (plan.files.as_slice(), plan.batch, out.json)
        && io::stderr().is_terminal()
        && !args.notify
    {
        let name = file_label(&only.input);
        out.note(&match out.locale {
            Locale::Tr => format!("{name} dönüştürülüyor. Durdurmak için Ctrl+C."),
            Locale::En => format!("Converting {name}. Press Ctrl+C to stop."),
        });
    }

    let reports = match session.convert_all(&plan) {
        Ok(reports) => reports,
        Err(err) => {
            return early_error(
                args,
                out,
                &explain_io(&err, out.locale).text(out.locale),
                exit::ERROR,
            );
        }
    };
    session.finish(&plan, &reports)
}

fn early_error(args: &ConvertArgs, out: Output, message: &str, code: u8) -> u8 {
    let code = out.error(message, code);
    if args.notify && notify_result("Udfora", message).is_err() && cfg!(windows) {
        wait_for_enter(out);
    }
    code
}

fn plan_error_text(err: PlanError, locale: Locale) -> String {
    match (err, locale) {
        (PlanError::OutputNeedsSingleDocument, Locale::Tr) => {
            "--output yalnızca tek bir belgeyle kullanılabilir; birden çok belge veya klasör için --output-dir kullanın".to_string()
        }
        (PlanError::OutputNeedsSingleDocument, Locale::En) => {
            "--output works with a single document only; use --output-dir for several documents or a folder".to_string()
        }
        (PlanError::OutputIsFolder, Locale::Tr) => {
            "--output bir klasörü gösteriyor; klasör vermek için --output-dir kullanın".to_string()
        }
        (PlanError::OutputIsFolder, Locale::En) => {
            "--output points to a folder; use --output-dir to choose a folder".to_string()
        }
        (PlanError::TooManyFiles(limit), Locale::Tr) => {
            format!("klasörde {limit} dosyadan fazlası var; daha küçük bir klasör verin")
        }
        (PlanError::TooManyFiles(limit), Locale::En) => {
            format!("the folder holds more than {limit} files; choose a smaller folder")
        }
    }
}

impl Session<'_> {
    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }

    /// Converts every file on a small pool of threads and returns the reports in plan order.
    fn convert_all(&self, plan: &Plan) -> io::Result<Vec<FileReport>> {
        let total = plan.files.len();
        #[cfg(windows)]
        let _menu_slot = if self.args.notify && total > 0 {
            self.out.note(pick(
                self.out.locale,
                "Dönüşüm sırada. Durdurmak için Ctrl+C.",
                "Queued for conversion. Press Ctrl+C to cancel.",
            ));
            Some(crate::menu_limit::acquire(&self.cancel)?)
        } else {
            None
        };
        let workers = if cfg!(windows) && self.args.notify {
            1
        } else {
            usize::from(self.args.jobs)
        };
        let next = AtomicUsize::new(0);
        let (sender, receiver) = mpsc::channel();
        let mut reports: Vec<Option<FileReport>> = Vec::new();
        reports.resize_with(total, || None);

        thread::scope(|scope| -> io::Result<()> {
            for worker in 0..workers.min(total) {
                let sender = sender.clone();
                let next = &next;
                let spawned = thread::Builder::new()
                    .name(crash::WORKER_THREAD.to_string())
                    .stack_size(WORKER_STACK_BYTES)
                    .spawn_scoped(scope, move || {
                        loop {
                            let index = next.fetch_add(1, Ordering::SeqCst);
                            let Some(file) = plan.files.get(index) else {
                                break;
                            };
                            if sender.send((index, self.convert_one(file))).is_err() {
                                break;
                            }
                        }
                    });
                match spawned {
                    Ok(_) => {}
                    // Fewer threads only make the batch slower.
                    Err(_) if worker > 0 => break,
                    Err(err) => return Err(err),
                }
            }
            drop(sender);
            let mut next_notice = Instant::now() + Duration::from_secs(3);
            let mut done = 0;
            while done < total {
                let response = if self.args.notify {
                    receiver.recv_timeout(next_notice.saturating_duration_since(Instant::now()))
                } else {
                    receiver
                        .recv()
                        .map_err(|_| mpsc::RecvTimeoutError::Disconnected)
                };
                let (index, report) = match response {
                    Ok(r) => r,
                    Err(mpsc::RecvTimeoutError::Disconnected) => {
                        return Err(io::Error::other("conversion worker stopped"));
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        next_notice = Instant::now() + Duration::from_secs(30);
                        if !self.cancelled() {
                            let progress = match self.out.locale {
                                Locale::Tr => format!(
                                    "Dönüşüm sürüyor. Tamamlanan belge sayısı {done}/{total}."
                                ),
                                Locale::En => {
                                    format!("Converting documents. {done} of {total} completed.")
                                }
                            };
                            if notify("Udfora", &progress).is_err() {
                                self.out.note(&progress);
                            }
                        }
                        continue;
                    }
                };
                done += 1;
                if report.code() != exit::CANCELLED {
                    let position = plan.batch.then_some((done, total));
                    self.print_report(&plan.files[index], &report, position);
                }
                reports[index] = Some(report);
            }
            Ok(())
        })?;
        Ok(reports.into_iter().flatten().collect())
    }

    fn convert_one(&self, file: &PlannedFile) -> FileReport {
        if self.cancelled() {
            return FileReport::failed(&ConvertError::Cancelled, self.out.locale);
        }
        // A defect triggered by one document must not take the rest of the batch down.
        let converted = catch_unwind(AssertUnwindSafe(|| self.convert_to_file(file)));
        let Ok(converted) = converted else {
            return FileReport::Failed {
                code: exit::ERROR,
                explanation: Explanation {
                    summary: pick(
                        self.out.locale,
                        "Udfora bu belgede beklenmeyen bir hatayla karşılaştı; çıktı yazılmadı.",
                        "Udfora hit an unexpected error in this document; no output was written.",
                    )
                    .to_string(),
                    detail: crash::take_last_place(),
                },
                diagnostics: Vec::new(),
            };
        };
        match converted {
            Ok((result, recommendation)) => self.converted_report(file, result, recommendation),
            // Ctrl+C reaches LibreOffice too, so its failure can arrive before our own flag is
            // looked at.
            Err(_) if self.cancelled() => {
                FileReport::failed(&ConvertError::Cancelled, self.out.locale)
            }
            Err(err) => {
                let mut report = FileReport::failed(&err, self.out.locale);
                if let (
                    ConvertError::ValidationFailed(reason),
                    FileReport::Failed { diagnostics, .. },
                ) = (&err, &mut report)
                    && !matches!(
                        reason.as_str(),
                        "pages.preview_unverified" | "auto.layout_unverified"
                    )
                {
                    *diagnostics = self.rejection_diagnostics(&file.input);
                }
                report
            }
        }
    }

    fn convert_to_file(
        &self,
        file: &PlannedFile,
    ) -> Result<(ConversionResult, Option<ConversionRecommendation>), ConvertError> {
        if self.args.mode == CliMode::Auto {
            let outcome = convert_file_auto(&file.input, Some(&file.output), &self.options)?;
            Ok((outcome.result, Some(outcome.recommendation)))
        } else {
            let result = convert_file(&file.input, Some(&file.output), &self.options)?;
            Ok((result, None))
        }
    }

    /// The engine's refusal names only codes. Converting once more in memory recovers the full
    /// explanations, so the user learns what is missing and not just that something is.
    fn rejection_diagnostics(&self, input: &Path) -> Vec<Diagnostic> {
        let repeat = || -> Result<ConversionResult, ConvertError> {
            let bytes = read_file_bounded(input, self.options.limits.max_compressed_bytes)?;
            let extension = input.extension().and_then(|e| e.to_str());
            let mut options = self.options.clone();
            if self.args.mode == CliMode::Auto {
                options.mode = match recommend_conversion_with_options(&bytes, extension, &options)
                {
                    Ok(choice) => choice.recommended_mode,
                    // Use the editable probe's error details when both PDF modes are blocked.
                    Err(ConvertError::ValidationFailed(code)) if code.starts_with("pdf.") => {
                        ConversionMode::Editable
                    }
                    Err(error) => return Err(error),
                };
            }
            convert_bytes_with_hint(&bytes, extension, &options)
        };
        let mut diagnostics = repeat().map(|r| r.diagnostics).unwrap_or_default();
        diagnostics.retain(|d| d.severity == DiagnosticSeverity::Error);
        diagnostics
    }

    fn converted_report(
        &self,
        file: &PlannedFile,
        mut result: ConversionResult,
        recommendation: Option<ConversionRecommendation>,
    ) -> FileReport {
        let degraded = !result.is_acceptable();
        // Serialised separately: JSON cannot hold a path that is not valid Unicode.
        let output = result
            .output_path
            .take()
            .unwrap_or_else(|| file.output.clone());
        let mut json = json!(result);
        json["output_path"] = json!(output.to_string_lossy());
        json["recommendation"] = json!(recommendation);
        FileReport::Converted {
            lines: self.report_lines(&result, recommendation.as_ref(), degraded),
            digest: udf_digest(&result.udf_bytes),
            check_print_edges: result
                .diagnostics
                .iter()
                .any(|d| d.code == "docx.inline_outside_print_area"),
            mode: result.mode,
            output,
            degraded,
            check_layout: recommendation.as_ref().is_some_and(|r| {
                !r.warnings_tr.is_empty()
                    || r.confidence != udfora_convert::RecommendationConfidence::High
            }) || result.diagnostics.iter().any(|d| {
                matches!(
                    d.code.as_str(),
                    "docx.math_rendered_as_text"
                        | "pages.rendered_from_preview"
                        | "visual_mode.adaptive_dpi_applied"
                        | "visual_mode.mixed_orientation"
                )
            }),
            json,
        }
    }

    fn report_lines(
        &self,
        result: &ConversionResult,
        recommendation: Option<&ConversionRecommendation>,
        degraded: bool,
    ) -> Vec<String> {
        let locale = self.out.locale;
        let mode = result.mode.label(locale);
        let mut lines = vec![match (recommendation.is_some(), locale) {
            (false, Locale::Tr) => format!("  Mod: {mode}"),
            (false, Locale::En) => format!("  Mode: {mode}"),
            (true, Locale::Tr) => format!("  Mod: {mode} (otomatik seçildi)"),
            (true, Locale::En) => format!("  Mode: {mode} (chosen automatically)"),
        }];
        if let Some(recommendation) = recommendation {
            lines.extend(recommendation_lines(recommendation, locale));
        }
        if degraded {
            lines.push(
                pick(
                    locale,
                    "  DİKKAT: Bu dosyada eksik içerik var. Resmî işlemde kullanmadan önce aslıyla karşılaştırın.",
                    "  WARNING: content is missing from this file. Compare it with the original before any official use.",
                )
                .to_string(),
            );
        }
        if result.mode == ConversionMode::VisualPreservation {
            lines.push(
                pick(
                    locale,
                    "  Metin: sayfa görüntülerinin içinde; düzenlenemez ve aranamaz",
                    "  Text: inside the page images; it cannot be edited or searched",
                )
                .to_string(),
            );
        } else if let Some(fidelity) = &result.validation.fidelity {
            // Rounded down, so that 100% is only shown when nothing is missing.
            let percent = (fidelity.text_preservation_ratio * 1000.0).floor() / 10.0;
            lines.push(match locale {
                Locale::Tr => format!(
                    "  Metin: %{} aktarıldı, Türkçe harfler {}/{}",
                    format!("{percent:.1}").replace('.', ","),
                    fidelity.turkish_chars_output,
                    fidelity.turkish_chars_source
                ),
                Locale::En => format!(
                    "  Text: {percent:.1}% carried over, Turkish letters {}/{}",
                    fidelity.turkish_chars_output, fidelity.turkish_chars_source
                ),
            });
        }
        lines.push(visual_line(&result.validation.visual.outcome, locale));
        lines.extend(diagnostic_lines(
            &result.diagnostics,
            DiagnosticSeverity::Info,
            locale,
        ));
        lines
    }

    /// Prints one report in a single write, so that parallel conversions do not mix their lines.
    fn print_report(
        &self,
        file: &PlannedFile,
        report: &FileReport,
        position: Option<(usize, usize)>,
    ) {
        // Desktop launchers can persist stdout and stderr in the session journal.
        // The summary notification handles this channel without identifying the document.
        if self.args.notify {
            return;
        }
        let locale = self.out.locale;
        let prefix = position.map_or_else(String::new, |(n, total)| format!("[{n}/{total}] "));
        let name = file_label(&file.input);
        if self.out.json {
            // The details are in the JSON document; only batch progress is worth a line here.
            if position.is_some() {
                let state = if report.code() == exit::OK {
                    pick(locale, "tamam", "done")
                } else {
                    pick(locale, "başarısız", "failed")
                };
                self.out.note(&format!("{prefix}{name}: {state}"));
            }
            return;
        }
        let mut lines = Vec::new();
        match report {
            FileReport::Converted {
                output,
                degraded,
                lines: details,
                ..
            } => {
                let state = if *degraded {
                    pick(
                        locale,
                        "eksik içerikle yazıldı",
                        "written with missing content",
                    )
                } else {
                    pick(locale, "dönüştürüldü", "converted")
                };
                lines.push(format!("{prefix}{name} -> {}: {state}", file_label(output)));
                lines.extend(details.iter().cloned());
            }
            FileReport::Failed {
                explanation,
                diagnostics,
                ..
            } => {
                lines.push(format!(
                    "{prefix}{name}: {}: {}",
                    pick(locale, "dönüştürülemedi", "not converted"),
                    explanation.text(locale)
                ));
                lines.extend(diagnostic_lines(
                    diagnostics,
                    DiagnosticSeverity::Error,
                    locale,
                ));
            }
        }
        self.out.note(&lines.join("\n"));
    }

    fn finish(&self, plan: &Plan, reports: &[FileReport]) -> u8 {
        let out = self.out;
        let code = self.exit_code(plan, reports);
        for (folder, err) in plan.unreadable.iter().filter(|_| !self.args.notify) {
            out.note(&format!(
                "{}: {}",
                file_label(folder),
                explain_io(err, out.locale).text(out.locale)
            ));
        }
        let summary = summary_line(plan, reports, out.locale);
        if plan.batch {
            out.note(&summary);
        } else if self.cancelled() {
            out.note(pick(out.locale, "İptal edildi.", "Cancelled."));
        }

        let opened = if self.args.open && !self.cancelled() {
            self.open_results(reports)
        } else {
            OpenReport::default()
        };
        let code = if opened.failed > 0 && code == exit::OK {
            if plan.batch {
                exit::BATCH_FAILURES
            } else {
                exit::ERROR
            }
        } else {
            code
        };
        let mut written = code;
        if out.json {
            let mut json = self.json(plan, reports, code);
            if self.args.open {
                json["open_failed_count"] = json!(opened.failed);
                json["open_dispatched_count"] = json!(opened.dispatched);
                json["open_changed_count"] = json!(opened.changed);
                json["open_skipped_count"] = json!(opened.skipped);
                json["exit_code"] = json!(code);
            }
            written = out.json(&json, code);
        } else if !self.args.notify {
            for report in reports {
                if let FileReport::Converted { output, .. } = report {
                    let status = out.path(output, code);
                    if status != code {
                        written = status;
                        break;
                    }
                }
            }
        }
        if self.args.notify {
            self.show_notification(plan, reports, &summary, &opened);
        }
        written
    }

    fn exit_code(&self, plan: &Plan, reports: &[FileReport]) -> u8 {
        if reports.iter().any(|r| r.code() == exit::CANCELLED) {
            return exit::CANCELLED;
        }
        if !plan.batch {
            return reports.first().map_or(exit::ERROR, FileReport::code);
        }
        let all_fine = plan.unreadable.is_empty() && reports.iter().all(|r| r.code() == exit::OK);
        match (all_fine, reports.is_empty()) {
            (true, false) => exit::OK,
            // Nothing in the folder could be converted; reporting success would hide that.
            (true, true) => exit::UNSUPPORTED,
            (false, _) => exit::BATCH_FAILURES,
        }
    }

    fn json(&self, plan: &Plan, reports: &[FileReport], code: u8) -> Value {
        let mut files: Vec<Value> = plan
            .files
            .iter()
            .zip(reports)
            .map(|(file, report)| self.file_json(file, report))
            .collect();
        if !plan.batch {
            return files.pop().unwrap_or(Value::Null);
        }
        let locale = self.out.locale;
        let counts = Counts::of(plan, reports);
        let unreadable = plan.unreadable.iter().map(|(folder, err)| {
            json!({
                "input": (!self.args.notify).then(|| folder.to_string_lossy()),
                "status": "failed",
                "exit_code": exit::ERROR,
                "error": explain_io(err, locale).text(locale),
            })
        });
        files.extend(unreadable);
        let skipped: Vec<Value> = plan
            .skipped
            .iter()
            .map(
                |(path, reason)| json!({ "path": (!self.args.notify).then(|| path.to_string_lossy()), "reason": reason.code() }),
            )
            .collect();
        json!({
            "exit_code": code,
            "summary": {
                "converted": counts.converted,
                "degraded": counts.degraded,
                "failed": counts.failed,
                "cancelled": counts.cancelled,
                "skipped": plan.skipped.len(),
            },
            "files": files,
            "skipped": skipped,
        })
    }

    fn file_json(&self, file: &PlannedFile, report: &FileReport) -> Value {
        let mut value = match report {
            FileReport::Converted { degraded, json, .. } => {
                let mut value = json.clone();
                value["status"] = json!(if *degraded { "degraded" } else { "converted" });
                value
            }
            FileReport::Failed {
                code,
                explanation,
                diagnostics,
            } => json!({
                "status": if *code == exit::CANCELLED { "cancelled" } else { "failed" },
                "error": explanation.text(self.out.locale),
                "diagnostics": diagnostics,
            }),
        };
        if self.args.notify {
            if let Some(fields) = value.as_object_mut() {
                fields.remove("output_path");
            }
        } else {
            value["input"] = json!(file.input.to_string_lossy());
        }
        value["requested_mode"] = json!(self.args.mode.code());
        value["exit_code"] = json!(report.code());
        value
    }

    fn open_results(&self, reports: &[FileReport]) -> OpenReport {
        let locale = self.out.locale;
        let mut opened = OpenReport::default();
        for report in reports {
            let FileReport::Converted {
                output,
                digest,
                degraded,
                ..
            } = report
            else {
                continue;
            };
            let name = if self.args.notify {
                "UDF".to_string()
            } else {
                file_label(output)
            };
            if *degraded {
                opened.skipped += 1;
                self.out.note(&format!(
                    "{name}: {}",
                    pick(
                        locale,
                        "eksik içerik nedeniyle otomatik açılmadı.",
                        "not opened automatically because content is missing."
                    )
                ));
                continue;
            }
            if opened.dispatched + opened.failed >= MAX_OPENED_FILES || self.cancelled() {
                opened.skipped += 1;
                continue;
            }
            if let Err(err) = open_verified_udf(output, digest) {
                opened.failed += 1;
                if matches!(err, udfora_platform::PlatformError::OutputChanged) {
                    opened.changed += 1;
                }
                self.out.note(&format!("{name}: {}", err.message(locale)));
            } else {
                opened.dispatched += 1;
            }
        }
        if opened.skipped > 0 && !self.args.notify {
            self.out.note(&open_skipped(opened.skipped, locale));
        }
        opened
    }

    /// Notifications carry counts, modes and reasons, never file names.
    fn show_notification(
        &self,
        plan: &Plan,
        reports: &[FileReport],
        summary: &str,
        opened: &OpenReport,
    ) {
        let locale = self.out.locale;
        let mut parts = vec![summary.to_string()];
        let visual = reports
            .iter()
            .filter(|r| {
                matches!(
                    r,
                    FileReport::Converted {
                        mode: ConversionMode::VisualPreservation,
                        ..
                    }
                )
            })
            .count();
        if visual > 0 {
            parts.push(match locale {
                Locale::Tr => format!("{visual} belgede Görsel Koruma kullanıldı. Metin düzenlenemez ve aranamaz."),
                Locale::En => format!("Visual Preservation was used for {visual} file(s). Text cannot be edited or searched."),
            });
        }
        if opened.dispatched > 0 {
            parts.push(match locale {
                Locale::Tr => format!(
                    "Varsayılan uygulamaya {} açma isteği gönderildi.",
                    opened.dispatched
                ),
                Locale::En => format!(
                    "Sent {} open request(s) to the default application.",
                    opened.dispatched
                ),
            });
        }
        if opened.skipped > 0 {
            parts.push(open_skipped(opened.skipped, locale));
        }
        if opened.changed > 0 {
            parts.push(udfora_platform::PlatformError::OutputChanged.message(locale));
        }
        let open_failed = opened.failed - opened.changed;
        if open_failed > 0 {
            parts.push(match locale {
                Locale::Tr => format!("{open_failed} UDF kaydedildi ancak açılamadı. Dosyaya sağ tıklayıp Birlikte Aç menüsünden UYAP Editörü’nü veya uygun bir uygulamayı seçin."),
                Locale::En => format!("{open_failed} UDF file(s) were saved but could not be opened. Right-click a file and use Open With to select UYAP Editor or another UDF application."),
            });
        }
        if reports.iter().any(|report| {
            matches!(
                report,
                FileReport::Converted {
                    check_print_edges: true,
                    ..
                }
            )
        }) {
            parts.push(pick(locale,
                "Bir görsel kaynak baskı alanını aşıyor. Resmin kenarlarını kaynakla karşılaştırın.",
                "An image exceeds the source print area. Compare its edges with the original."
            ).to_string());
        }
        if reports.iter().any(|r| {
            matches!(
                r,
                FileReport::Converted {
                    check_layout: true,
                    ..
                }
            )
        }) {
            parts.push(
                pick(
                    locale,
                    "Kullanmadan önce sayfa düzenini ve küçük yazıları kaynakla karşılaştırın.",
                    "Compare the layout and small print with the source before use.",
                )
                .to_string(),
            );
        }
        let first_failure = reports.iter().find_map(|r| match r {
            FileReport::Failed { explanation, .. } => Some(explanation.summary.clone()),
            FileReport::Converted { .. } => None,
        });
        parts.extend(first_failure);
        if plan.files.is_empty() {
            parts.push(
                pick(
                    locale,
                    "Dönüştürülebilir belge bulunamadı.",
                    "No convertible document was found.",
                )
                .to_string(),
            );
        }
        let notice = parts.join("\n");
        if notify_result("Udfora", &notice).is_ok() {
            return;
        }
        // Explorer uses the console. Unix notification services can be absent, too.
        self.out.note(&notice);
        if cfg!(windows) {
            wait_for_enter(self.out);
        } else {
            self.out.note(pick(
                locale,
                "Masaüstü bildirimi gösterilemedi.",
                "The desktop notification could not be shown.",
            ));
        }
    }
}

fn open_skipped(skipped: usize, locale: Locale) -> String {
    match locale {
        Locale::Tr => format!(
            "{skipped} dosya için açma isteği gönderilmedi. En fazla {MAX_OPENED_FILES} doğrulanmış dosya otomatik açılır."
        ),
        Locale::En => format!(
            "Skipped {skipped} file(s). Automatic opening is limited to {MAX_OPENED_FILES} verified files."
        ),
    }
}

/// Explorer closes the console window as soon as the program ends, taking the report with it.
fn wait_for_enter(out: Output) {
    if io::stdin().is_terminal() {
        out.note(pick(
            out.locale,
            "\nPencere 15 saniye içinde kapanacak. Hemen kapatmak için Enter'a basın.",
            "\nThis window closes in 15 seconds. Press Enter to close it now.",
        ));
        let (sender, receiver) = mpsc::sync_channel(1);
        let _ = thread::Builder::new().spawn(move || {
            let _ = io::stdin().read_line(&mut String::new());
            let _ = sender.send(());
        });
        let _ = receiver.recv_timeout(Duration::from_secs(15));
    }
}

struct Counts {
    converted: usize,
    degraded: usize,
    failed: usize,
    cancelled: usize,
}

impl Counts {
    fn of(plan: &Plan, reports: &[FileReport]) -> Self {
        let mut counts = Self {
            converted: 0,
            degraded: 0,
            failed: plan.unreadable.len(),
            cancelled: 0,
        };
        for report in reports {
            match report {
                FileReport::Converted { degraded: true, .. } => counts.degraded += 1,
                FileReport::Converted { .. } => counts.converted += 1,
                FileReport::Failed { code, .. } if *code == exit::CANCELLED => {
                    counts.cancelled += 1;
                }
                FileReport::Failed { .. } => counts.failed += 1,
            }
        }
        counts
    }
}

fn summary_line(plan: &Plan, reports: &[FileReport], locale: Locale) -> String {
    let counts = Counts::of(plan, reports);
    let skipped = plan.skipped.len();
    let parts = [
        (counts.converted, true, "dönüştürüldü", "converted"),
        (
            counts.degraded,
            false,
            "eksik içerikle yazıldı",
            "written with missing content",
        ),
        (counts.failed, false, "dönüştürülemedi", "not converted"),
        (counts.cancelled, false, "iptal edildi", "cancelled"),
        (skipped, false, "atlandı", "skipped"),
    ];
    let text: Vec<String> = parts
        .iter()
        .filter(|(count, always, ..)| *count > 0 || *always)
        .map(|(count, _, tr, en)| format!("{count} {}", pick(locale, tr, en)))
        .collect();
    let mut line = format!("{}: {}", pick(locale, "Sonuç", "Result"), text.join(", "));
    if skipped > 0 {
        line.push_str(pick(
            locale,
            " (desteklenmeyen türler, .udf dosyaları ve alt klasörler; alt klasörler için --recursive)",
            " (unsupported types, .udf files and subfolders; use --recursive for subfolders)",
        ));
    }
    line
}
