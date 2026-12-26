// SPDX-License-Identifier: GPL-3.0-or-later
//! Build a Cargo local registry containing only the reviewed Linux and Windows sources.
//! Cargo still needs the locked public index records for inactive target dependencies.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

use super::{REGISTRY, Result, check_archive};

fn index_path(name: &str) -> Result<PathBuf> {
    if name.is_empty()
        || !name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
    {
        return Err("Invalid crate name / Geçersiz paket adı".into());
    }
    let lower = name.to_ascii_lowercase();
    let dir = match lower.len() {
        1 | 2 => lower.len().to_string(),
        3 => format!("3/{}", &lower[..1]),
        _ => format!("{}/{}", &lower[..2], &lower[2..4]),
    };
    Ok(Path::new(&dir).join(lower))
}

// Never copy the cache file. Its framing, headers and other versions are local state.
// If Cargo changes its sparse cache layout, fail rather than guess another source.
// The assembly script also verifies the digest of the *entire* reviewed registry.
fn index_line(data: &[u8], name: &str, version: &str, sha: &str) -> Result<Vec<u8>> {
    let mut fields = data.split(|b| *b == 0);
    if fields.any(|f| f == version.as_bytes())
        && let Some(line) = fields.next()
    {
        let mut row: Value = serde_json::from_slice(line)?;
        if row["name"] == name && row["vers"] == version && row["cksum"] == sha {
            // Cargo added this field after some of the releases in our lockfile.
            row.as_object_mut().ok_or("index")?.remove("pubtime");
            let mut line = serde_json::to_vec(&row)?;
            line.push(b'\n');
            return Ok(line);
        }
    }
    Err("Missing or stale registry entry / Paket dizini eksik veya güncel değil".into())
}

fn selected(project: &Path) -> Result<BTreeSet<String>> {
    let mut selected = BTreeSet::new();
    for target in [
        "x86_64-unknown-linux-gnu",
        "aarch64-unknown-linux-gnu",
        "x86_64-pc-windows-gnu",
        "aarch64-pc-windows-gnullvm",
        "x86_64-pc-windows-msvc",
        "aarch64-pc-windows-msvc",
    ] {
        let result = Command::new("cargo")
            .current_dir(project)
            .args([
                "metadata",
                "--frozen",
                "--no-default-features",
                "--format-version",
                "1",
                "--filter-platform",
                target,
            ])
            .output()?;
        if !result.status.success() {
            return Err(format!("Missing dependencies / Eksik bağımlılıklar  {target}").into());
        }
        let data: Value = serde_json::from_slice(&result.stdout)?;
        for pkg in data["packages"].as_array().ok_or("packages")? {
            if pkg["source"] == REGISTRY {
                selected.insert(pkg["id"].as_str().ok_or("id")?.to_owned());
            }
        }
    }
    Ok(selected)
}

pub(super) fn write(
    project: &Path,
    out: &Path,
    packages: &[Value],
    locked: &BTreeMap<String, String>,
    ledger: &str,
) -> Result<()> {
    let mut needed = selected(project)?;
    // A cold Cargo resolver also opens some Windows manifests before pruning its graph.
    // These are pinned separately from the active packages reported by metadata.
    let extra = fs::read_to_string(project.join("LICENSES/third-party/resolver.tsv"))?;
    let mut manifests = BTreeSet::new();
    for row in extra.lines().skip(1) {
        let (id, hash) = row.split_once('\t').ok_or("resolver.tsv")?;
        if locked.get(id).map(String::as_str) != Some(hash) || !manifests.insert(id) {
            return Err("Stale resolver input / Eski bağımlılık kaydı".into());
        }
    }
    let held = ledger
        .lines()
        .filter_map(|row| {
            let mut fields = row.split('\t');
            let id = fields.next()?;
            (fields.nth(3)? == "hold").then_some(id)
        })
        .collect::<BTreeSet<_>>();
    let mut index = BTreeMap::<PathBuf, BTreeMap<String, Vec<u8>>>::new();
    fs::create_dir(out)?;
    for pkg in packages.iter().filter(|p| p["source"] == REGISTRY) {
        let name = pkg["name"].as_str().ok_or("name")?;
        let version = pkg["version"].as_str().ok_or("version")?;
        let id = format!("{name}-{version}");
        let sha = locked.get(&id).ok_or("Cargo.lock")?;
        let manifest = Path::new(pkg["manifest_path"].as_str().ok_or("manifest_path")?);
        let src = manifest.ancestors().nth(2).ok_or("src")?;
        let registry = src.ancestors().nth(2).ok_or("registry")?;
        let key = src.file_name().ok_or("cache")?;
        let path = index_path(name)?;
        let bytes = fs::read(registry.join("index").join(key).join(".cache").join(&path))?;
        let line = index_line(&bytes, name, version, sha)?;
        index
            .entry(path)
            .or_default()
            .insert(version.to_owned(), line);
        if needed.remove(pkg["id"].as_str().ok_or("id")?) || manifests.remove(id.as_str()) {
            if held.contains(id.as_str()) || name == "zune-heic" {
                return Err(format!("Blocked source / Dağıtımı bekleyen kaynak  {id}").into());
            }
            let file = format!("{id}.crate");
            let dest = out.join(&file);
            fs::copy(registry.join("cache").join(key).join(file), &dest)?;
            check_archive(&dest, sha)?;
        }
    }
    if !needed.is_empty() || !manifests.is_empty() || index.is_empty() {
        return Err("Incomplete registry / Eksik paket dizini".into());
    }
    for (path, versions) in index {
        let file = out.join("index").join(path);
        fs::create_dir_all(file.parent().ok_or("index")?)?;
        fs::write(file, versions.into_values().flatten().collect::<Vec<_>>())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_contains_only_the_locked_record() -> Result<()> {
        let data =
            b"private\0other\0{}\x001.2.3\0{\"name\":\"ab\",\"vers\":\"1.2.3\",\"cksum\":\"abc\"}\0";
        let line = index_line(data, "ab", "1.2.3", "abc")?;
        assert_eq!(serde_json::from_slice::<Value>(&line)?["name"], "ab");
        assert!(index_line(data, "ab", "1.2.3", "def").is_err());
        assert!(index_line(data, "ab", "2.0", "abc").is_err());
        assert!(index_line(data, "xx", "1.2.3", "abc").is_err());
        assert!(index_path("../ab").is_err());
        assert_eq!(index_path("Ab")?, Path::new("2/ab"));
        assert_eq!(index_path("syn")?, Path::new("3/s/syn"));
        assert_eq!(index_path("serde")?, Path::new("se/rd/serde"));
        Ok(())
    }
}
