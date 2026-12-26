# Test policy

Use synthetic material and a private output directory. Never attach a real case file or a complete test log to an issue. The conversion, screen and signature checks answer different questions. See the [earlier measurements](PHASE-04.md) and [device checks](PHASE-05.md) for the scope of each result.

| Tier | When | Evidence |
| --- | --- | --- |
| FAST | While developing | Formatting, target compilation, targeted Clippy with warnings denied, crate units and a relevant regression |
| FULL | Before a PR, integration or major milestone | Locked workspace and integration tests, security cases, license notices, feature selections, scripts, startup and applicable platform builds |
| EXTENDED | Substantial engine changes and release candidates | Selected editor views, comparison with the source, stress measurements and native platform checks |

## FAST

```sh
scripts/check.sh fast udfora-render
scripts/check.sh fast udfora-convert --test phase03_engine_regressions docx04::
scripts/check.sh fast udfora-convert --test local_renderer writer_must_not_approve
scripts/check.sh fast udfora-desktop
```

Choose the target that guards the change. Preserve the existing case and add a [regression](../tests/regression/README.md) with both a failing case and a control. The desktop and CLI must use the same conversion decision. Check both locales and a missing component when applicable.

## FULL

The primary workspace run enables `--all-features` to preserve the original codec regressions. Recheck the beta choices with `--no-default-features` for the CLI, platform, media path and workspace compilation. The standalone notices example checks both locked metadata and the filtered registry. Keep counts of distinct tests separate from runs across configurations.

For the beta, use Rust 1.100.1 with matching rustfmt and Clippy, ShellCheck 0.12.0, actionlint 1.7.12 and cargo-deny 0.22.3. The local wrapper needs Bash and Cargo. CI checks the minimum Rust version separately. The beta build and the lint jobs use the same Rust toolchain so that a new lint on a hosted runner cannot silently change the release criteria. The advisory DB and dependency acquisition are build-time operations. They are separate from conversion. For required office checks provide a trusted installation of Writer, Calc and the test fonts. Run as a regular user.

```sh
UDFORA_REQUIRE_LIBREOFFICE=1 UDFORA_CHECK_LOGS=.local-fixtures/full-local scripts/check.sh full
```

The parent folder must exist. Choose a new log directory or omit the log variable for automatic cleanup. Each row of `results.tsv` links a log number to an exit code. A partial set of rows after interruption is incomplete. Investigate failures before continuing. The summary counts executions. Repeated feature configurations run some tests again. Two ignored child helpers are started by their parent process tests. A missing LibreOffice without the required flag prints a skip notice. Do not claim those tests ran.

[CI](../.github/workflows/ci.yml) adds the six native runner configurations and a minimum Rust check. A manual workflow dispatch can exercise unsigned packaging after the prerequisite jobs pass. It never publishes artifacts. A local cross-target check such as `cargo clippy --locked --workspace --all-targets --target aarch64-pc-windows-msvc -- -D warnings` checks types and lints. Use separate records for linking, execution and native verification.

The [manual preparation workflow](../.github/workflows/release.yml) checks a single revision, runs CI and only rehearses unsigned packaging. No repository write permission is granted. On the Linux assembly host FULL also runs `scripts/test-distribution.sh`. This small synthetic fixture checks rejection of mismatched hashes, a stale top-level index, altered source, incomplete Mac inputs, unexpected files and linked package groups. It exercises holds in both the current tree and a separate Mac source snapshot without generating actual release artifacts. Use [the separate assembly procedure](DISTRIBUTION.md) for private builds.

The scoped source tests also reject extra archives, held source, a macOS group mixed into the limited set and registry drift. Keep the Linux and Windows receipt separate from the complete private assembly.

When changing Linux menu removal, keep the watcher test in `crates/udfora-cli/tests/cli/desktop.rs` and check the affected live file manager. Select two synthetic files, convert with the application closed, request the same output again, remove the commands and reinstall. The application must preserve both files and terminate. The file manager must stay open. Do not remove its shared directories.

## EXTENDED

Use the isolated Linux lab with GNU time and SHA-256 tools. Supply a TSV file without a header. The four required fields are a unique case name, `auto`/`editable`/`visual`, a synthetic source path, and a view count. Optionally append the verified source and UDF SHA-256 digests as two additional fields. Reusing an observation requires both values and the same relevant viewer environment. Changed digests stop the run for inspection. Never update a baseline to silence a failure.

```sh
mkdir -p .local-fixtures
lab=$(mktemp -d .local-fixtures/example.XXXXXXXX)
printf 'İşlem 100,00 TL\n' > "$lab/plain.txt"
printf 'plain\tauto\t%s\t0\n' "$lab/plain.txt" > "$lab/cases.tsv"
UDFORA_BIN="$PWD/target/release/udfora" scripts/check.sh extended "$lab/cases.tsv" "$lab/results"
```

Keep new output separate from previous evidence. The script runs only positive conversions, verifies that source bytes are unchanged, validates the UDF and records elapsed time, CPU times, per-process peak RSS and file-system output blocks. An expected refusal needs a separate negative test asserting the reason, nonzero status and absence of an output. Peak RSS from GNU time measures processes individually. Measure the entire process tree separately.

With a positive view count set `UYAP_HOME` to the official editor directory and `JAVA` to a compatible executable. The [capture helper](../scripts/uyap-capture.sh) uses Xvfb, xauth, bubblewrap, xdotool and scrot on Linux. It launches a temporary home and a 200 MiB Java heap, isolates the network and hides device and runtime sockets. Use a disposable account without secrets. Its read-only system mount still exposes local files. The helper does not sign anything. A title timestamp indicates a visible window, not full page rendering. Wheel steps are views, not proof of page count.

Compare source values, headings, table borders, page numbers, image edges, reading order and footnotes independently. Check the first and last item of each section. For large visual documents verify all measurements and visually inspect every changed region. A UDF round trip cannot identify data lost before parsing. Track display zoom and distinguish a simulated print from physical printing. [Official editor and signature procedures](SIGNING.md) require a separate record.

Before external distribution, review all failures, open license records, target ABI, package contents, source availability, signature status and manual [platform checks](PLATFORM-INTEGRATION.md). Keep local evidence and build products outside the source snapshot.
