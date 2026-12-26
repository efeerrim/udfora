// SPDX-License-Identifier: GPL-3.0-or-later
//! Offline packaging helper. This is deliberately separate from the installed CLI.

use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::error::Error;
use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::{self, Write as _};
use std::path::{Component, Path};
use std::process::Command;

use serde_json::Value;
use sha2::{Digest, Sha256};

#[path = "third_party_notices/offline.rs"]
mod offline;

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const REGISTRY: &str = "registry+https://github.com/rust-lang/crates.io-index";

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn check_archive(archive: &Path, expected: &str) -> Result<()> {
    let mut sha = Sha256::new();
    io::copy(&mut File::open(archive)?, &mut sha)?;
    if format!("{:x}", sha.finalize()) != expected {
        return Err("Cargo.lock mismatch / Paket özeti uyuşmuyor".into());
    }
    Ok(())
}

// A source bundle is built only after checking the registry archives. Cargo
// vendor records each original package checksum and hashes of its unpacked files.
// Check the latter too, including assets not normally compiled for this target.
fn check_vendored(root: &Path, expected: &str) -> Result<()> {
    let sums: Value = serde_json::from_slice(&read_notice(root, ".cargo-checksum.json")?)?;
    if sums["package"].as_str() != Some(expected) {
        return Err("Vendored package checksum mismatch / Paket özeti uyuşmuyor".into());
    }
    let files = sums["files"]
        .as_object()
        .filter(|map| !map.is_empty())
        .ok_or("files")?;
    for (name, hash) in files {
        let mut path = root.to_path_buf();
        for component in Path::new(name).components() {
            let Component::Normal(part) = component else {
                return Err("vendor path".into());
            };
            path.push(part);
            if path.symlink_metadata()?.is_symlink() {
                return Err("vendor symlink".into());
            }
        }
        check_archive(&path, hash.as_str().ok_or("package file checksum")?)?;
    }
    Ok(())
}

// Cargo validates the TOML itself with --locked. Read only the flat string
// fields of its generated v4 package records. Reject other registry layouts.
fn checksums(lock: &str) -> Result<BTreeMap<String, String>> {
    let mut map = BTreeMap::new();
    for entry in lock.split("[[package]]").skip(1) {
        let field = |key| {
            entry.lines().find_map(|line| {
                let (name, value) = line.split_once(" = ")?;
                (name == key).then(|| value.trim_matches('"'))
            })
        };
        let Some(source) = field("source") else {
            continue;
        };
        if source != REGISTRY {
            return Err("Unsupported registry / Desteklenmeyen paket kaynağı".into());
        }
        let id = format!(
            "{}-{}",
            field("name").ok_or("name")?,
            field("version").ok_or("version")?
        );
        if map
            .insert(id, field("checksum").ok_or("checksum")?.into())
            .is_some()
        {
            return Err("Duplicate dependency / Yinelenen bağımlılık".into());
        }
    }
    Ok(map)
}

fn read_notice(root: &Path, relative: &str) -> Result<Vec<u8>> {
    // A number of dependencies store their copyright grants inline, e.g.
    // WebGL registry comments. Select only the reviewed, digest-pinned bytes.
    let (relative, range) = match relative.split_once("#bytes=") {
        Some((path, selection)) => {
            let (start, end) = selection.split_once('-').ok_or("bytes")?;
            (path, Some(start.parse::<usize>()?..=end.parse::<usize>()?))
        }
        None => (relative, None),
    };
    let mut file = root.to_path_buf();
    for part in Path::new(relative).components() {
        let Component::Normal(name) = part else {
            return Err("Invalid notice path / Geçersiz bildirim yolu".into());
        };
        file.push(name);
        if fs::symlink_metadata(&file)?.is_symlink() {
            return Err("Unexpected symlink / Beklenmeyen sembolik bağ".into());
        }
    }
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.len() > 8 * 1024 * 1024 || metadata.len() == 0 {
        return Err("Invalid notice / Geçersiz bildirim".into());
    }
    let data = fs::read(file)?;
    match range {
        Some(range) => Ok(data
            .get(range)
            .filter(|s| !s.is_empty())
            .ok_or("bytes")?
            .to_owned()),
        None => Ok(data),
    }
}

fn is_notice(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    [
        "LICENSE",
        "LICENCE",
        "COPYING",
        "COPYRIGHT",
        "UNLICENSE",
        "NOTICE",
        "THIRDPARTYNOTICES",
        "OFL",
        "CC0",
        "AUTHORS",
    ]
    .iter()
    .any(|prefix| upper.starts_with(prefix))
}

// A human review belongs to one exact crate and one flagged file. Never carry
// a decision across a dependency update, or let two rows cover the same item.
fn check_assessment(
    ledger: &str,
    review: &BTreeSet<String>,
    locked: &BTreeMap<String, String>,
) -> Result<()> {
    let mut rows = ledger.lines();
    if rows.next()
        != Some("package\treview_item\tcrate_sha256\tpackage_scope\tdisposition\tbasis_and_action")
    {
        return Err("Invalid ASSESSMENT.tsv header / Geçersiz değerlendirme başlığı".into());
    }
    let mut remaining = review.clone();
    for (index, row) in rows.enumerate() {
        let fields: Vec<_> = row.split('\t').collect();
        if fields.len() != 6
            || fields.iter().any(|field| field.trim().is_empty())
            || locked.get(fields[0]).map(String::as_str) != Some(fields[2])
            || !matches!(fields[4], "hold" | "source" | "notice")
            || !remaining.remove(&format!("{}\t{}\n", fields[0], fields[1]))
        {
            return Err(format!("ASSESSMENT.tsv line / satır {}", index + 2).into());
        }
    }
    if let Some(item) = remaining.first() {
        return Err(format!("Review required / İnceleme gerekli   {}", item.trim_end()).into());
    }
    Ok(())
}

#[derive(Default)]
struct Report {
    packages: String,
    files: BTreeSet<String>,
    texts: BTreeMap<String, Vec<u8>>,
    review: BTreeSet<String>,
}

impl Report {
    // Rust distributes the standard library's third-party notices separately
    // from Cargo.lock. Minimal toolchains may not have the documentation.
    fn add_rust_library(&mut self) {
        let name = "share/doc/rust/COPYRIGHT-library.html";
        let text = Command::new(env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
            .args(["--print", "sysroot"])
            .output()
            .ok()
            .filter(|result| result.status.success())
            .and_then(|result| String::from_utf8(result.stdout).ok())
            .and_then(|root| read_notice(Path::new(root.trim_end()), name).ok());
        match text {
            Some(bytes) => self.add("rust-std", "asset", name, "toolchain", bytes),
            None => {
                self.review.insert(format!("rust-std\t{name}\n"));
            }
        }
    }

    fn add(&mut self, id: &str, role: &str, path: &str, origin: &str, bytes: Vec<u8>) {
        let hash = digest(&bytes);
        self.files.insert(format!(
            "{id}\t{role}\t{path}\t{origin}\ttexts/{hash}.txt\n"
        ));
        self.texts.entry(hash).or_insert(bytes);
    }

    fn add_package(
        &mut self,
        pkg: &Value,
        id: &str,
        sha: &str,
        extras: &Path,
        supplements: &str,
    ) -> Result<()> {
        let root = Path::new(pkg["manifest_path"].as_str().ok_or("manifest_path")?)
            .parent()
            .ok_or("Cargo.toml")?;
        let index = root.parent().ok_or("index")?;
        if index.ends_with("vendor")
            && index.canonicalize()? == extras.join("../../vendor").canonicalize()?
        {
            check_vendored(root, sha)?;
        } else {
            let archive = index
                .parent()
                .and_then(Path::parent)
                .ok_or("registry")?
                .join("cache")
                .join(index.file_name().ok_or("index")?)
                .join(format!("{id}.crate"));
            check_archive(&archive, sha)?;
        }

        let mut roots = 0;
        for entry in fs::read_dir(root)? {
            let entry = entry?;
            let name = entry.file_name().into_string().map_err(|_| "UTF-8")?;
            if is_notice(&name) && !entry.file_type()?.is_dir() {
                if name.contains(['\n', '\t', '\r']) {
                    return Err("Invalid filename / Geçersiz dosya adı".into());
                }
                self.add(id, "root", &name, "crate", read_notice(root, &name)?);
                if !name.starts_with("AUTHORS") {
                    roots += 1;
                }
            }
        }

        let mut source = false;
        for row in supplements.lines().skip(1) {
            if row.split('\t').next() != Some(id) {
                continue;
            }
            let fields: Vec<_> = row.split('\t').collect();
            let [_, role, path, origin, expected] = fields.as_slice() else {
                return Err("Invalid entry / Geçersiz kayıt".into());
            };
            let bytes = if let Some(local) = path.strip_prefix("crate/") {
                read_notice(root, local)?
            } else {
                read_notice(extras, path)?
            };
            if digest(&bytes) != *expected {
                return Err(format!("{id} {path} checksum mismatch / Özet uyuşmuyor").into());
            }
            match *role {
                "source" | "license" => source = true,
                "review" => {
                    self.review.insert(format!("{id}\t{path}\n"));
                }
                "asset" => (),
                _ => return Err("Unknown role / Bilinmeyen tür".into()),
            }
            self.add(id, role, path, origin, bytes);
        }
        let license = pkg["license"].as_str().unwrap_or("NOASSERTION");
        if (roots == 0 && !source) || license == "NOASSERTION" || !pkg["license_file"].is_null() {
            self.review.insert(format!("{id}\tCargo.toml\n"));
        }
        // Preserve the published names, omit contact addresses from the index.
        let authors = pkg["authors"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(|s| s.split('<').next().unwrap_or_default().trim())
            .filter(|s| !s.is_empty() && !s.contains('@'))
            .collect::<Vec<_>>()
            .join(", ");
        let line = format!("{id}\t{license}\t{sha}\t{roots}\t{authors}");
        if line.contains(['\r', '\n']) || line.split('\t').count() != 5 {
            return Err("Invalid metadata / Geçersiz paket bilgisi".into());
        }
        writeln!(self.packages, "{line}")?;
        Ok(())
    }

    fn write(&self, out: &Path) -> Result<()> {
        // Never merge with an old or unrelated package directory.
        fs::create_dir(out)?;
        let write = |name: &str, bytes: &[u8]| File::create_new(out.join(name))?.write_all(bytes);
        fs::create_dir(out.join("texts"))?;
        for (hash, text) in &self.texts {
            write(&format!("texts/{hash}.txt"), text)?;
        }
        let packages = format!(
            "package\tlicense\tcrate_sha256\troot_files\tauthors\n{}",
            self.packages
        );
        write("packages.tsv", packages.as_bytes())?;
        let files = format!(
            "package\trole\tfile\torigin\ttext\n{}",
            self.files.iter().cloned().collect::<String>()
        );
        write("files.tsv", files.as_bytes())?;
        let review = format!(
            "package\treview_item\n{}",
            self.review.iter().cloned().collect::<String>()
        );
        write("REVIEW.tsv", review.as_bytes())?;
        write(
            "README.md",
            include_bytes!("../../../LICENSES/third-party/README.md"),
        )?;
        Ok(())
    }
}

fn main() -> Result<()> {
    let mut args = env::args_os().skip(1);
    let output = args.next().ok_or("OUTPUT_DIR")?;
    let registry = match args.next() {
        None => None,
        Some(arg) if arg == "--linux-windows" => Some(args.next().ok_or("REGISTRY")?),
        Some(_) => return Err("OUTPUT_DIR [--linux-windows REGISTRY]".into()),
    };
    if args.next().is_some() || output.is_empty() {
        return Err("OUTPUT_DIR".into());
    }
    if Path::new(&output).try_exists()? {
        return Err("Output already exists / Çıktı zaten var".into());
    }
    let project = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let metadata = Command::new("cargo")
        .current_dir(&project)
        .args([
            "metadata",
            "--locked",
            "--offline",
            "--all-features",
            "--format-version",
            "1",
        ])
        .output()?;
    if !metadata.status.success() {
        return Err("Offline Cargo data unavailable / Çevrimdışı Cargo verileri eksik".into());
    }
    let metadata: Value = serde_json::from_slice(&metadata.stdout)?;
    let locked = checksums(&fs::read_to_string(project.join("Cargo.lock"))?)?;
    let mut pending = locked.clone();
    let extras = project.join("LICENSES/third-party");
    let supplements = fs::read_to_string(extras.join("supplements.tsv"))?;
    let mut report = Report::default();
    for row in supplements.lines().skip(1) {
        let (id, _) = row.split_once('\t').ok_or("supplements.tsv")?;
        if !locked.contains_key(id) {
            report
                .review
                .insert(format!("{id}\tstale supplements.tsv\n"));
        }
    }
    let members = metadata["workspace_members"]
        .as_array()
        .ok_or("workspace_members")?;
    for pkg in metadata["packages"].as_array().ok_or("packages")? {
        if pkg["source"].is_null() {
            if !members.contains(&pkg["id"]) {
                return Err("Unexpected local package / Beklenmeyen yerel paket".into());
            }
            continue;
        }
        let name = pkg["name"].as_str().ok_or("name")?;
        let version = pkg["version"].as_str().ok_or("version")?;
        let id = format!("{name}-{version}");
        let checksum = pending.remove(&id).ok_or("Cargo.lock")?;
        report
            .add_package(pkg, &id, &checksum, &extras, &supplements)
            .map_err(|err| format!("{id} — {err}"))?;
    }
    if !pending.is_empty() || report.packages.is_empty() {
        return Err("Incomplete inventory / Eksik bağımlılık listesi".into());
    }
    report.add(
        "udfora",
        "asset",
        "Unicode-3.0.txt",
        "CLDR",
        read_notice(&project.join("LICENSES"), "Unicode-3.0.txt")?,
    );
    report.add_rust_library();
    report.write(Path::new(&output))?;
    // Keep the new inventory available for inspection even if packaging stops.
    let ledger = fs::read_to_string(extras.join("ASSESSMENT.tsv"))?;
    check_assessment(&ledger, &report.review, &locked)?;
    if let Some(registry) = registry {
        offline::write(
            &project,
            Path::new(&registry),
            metadata["packages"].as_array().ok_or("packages")?,
            &locked,
            &ledger,
        )?;
    }
    eprintln!(
        "{} packages / paket. {} items for review / kayıt incelenecek. See / Bkz. REVIEW.tsv",
        report.packages.lines().count(),
        report.review.len()
    );
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn assessment_covers_each_exact_flag_once() {
        let header =
            "package\treview_item\tcrate_sha256\tpackage_scope\tdisposition\tbasis_and_action\n";
        let row = "dep-1\tNOTICE\tabc\tLinux\thold\tContact the author\n";
        let ledger = format!("{header}{row}");
        let locked = BTreeMap::from([("dep-1".into(), "abc".into())]);
        let items = BTreeSet::from(["dep-1\tNOTICE\n".into()]);
        assert!(check_assessment(&ledger, &items, &locked).is_ok());
        for invalid in [
            header.to_owned(),
            format!("{ledger}{row}"),
            ledger.replace("abc", "def"),
            ledger.replace("NOTICE", "COPYING"),
            ledger.replace("hold", "unknown"),
            ledger.replace("hold", "cleared"),
            ledger.replace("Contact the author", " "),
        ] {
            assert!(check_assessment(&invalid, &items, &locked).is_err());
        }
    }

    #[test]
    fn only_reads_regular_relative_supplements() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        fs::write(root.join("NOTICE"), "text")?;
        assert_eq!(read_notice(root, "NOTICE")?, b"text");
        assert_eq!(read_notice(root, "NOTICE#bytes=1-2")?, b"ex");
        assert!(read_notice(root, "NOTICE#bytes=2-8").is_err());
        assert!(read_notice(root, "NOTICE#bytes=2-1").is_err());
        assert!(read_notice(root, "../other").is_err());
        assert!(read_notice(root, "/absolute").is_err());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root.join("NOTICE"), root.join("alias"))?;
            assert!(read_notice(root, "alias").is_err());
        }
        Ok(())
    }

    #[test]
    fn refuses_wrong_checksum_and_unexpected_source() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let archive = temp.path().join("foo.crate");
        fs::write(&archive, b"one")?;
        let hash = digest(b"one");
        check_archive(&archive, &hash)?;
        fs::write(&archive, b"two")?;
        assert!(check_archive(&archive, &hash).is_err());
        let lock = "[[package]]\nname = \"foo\"\nversion = \"1\"\nsource = \"git+other\"\n";
        assert!(checksums(lock).is_err());
        Ok(())
    }

    #[test]
    fn verifies_vendored_assets_even_when_not_compiled() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let asset = temp.path().join("LICENSE");
        let checksum = digest(b"upstream");
        let sums = serde_json::json!({"package":checksum,"files":{"LICENSE":digest(b"notice")}});
        fs::write(temp.path().join(".cargo-checksum.json"), sums.to_string())?;
        fs::write(&asset, "notice")?;
        check_vendored(temp.path(), &checksum)?;
        assert!(check_vendored(temp.path(), "wrong").is_err());
        fs::write(&asset, "altered")?;
        assert!(check_vendored(temp.path(), &checksum).is_err());
        Ok(())
    }

    #[test]
    fn notice_output_does_not_replace_an_existing_directory() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let marker = temp.path().join("README.md");
        fs::write(&marker, "keep")?;
        assert!(Report::default().write(temp.path()).is_err());
        assert_eq!(fs::read_to_string(marker)?, "keep");
        Ok(())
    }
}
