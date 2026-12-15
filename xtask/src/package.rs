//! Build reproducible release tarballs.

use std::fs;
use std::io::{BufWriter, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;

const TARGETS: [(&str, &str); 2] = [
    ("x86_64-unknown-linux-musl", "x86_64"),
    ("aarch64-unknown-linux-musl", "aarch64"),
];

static VERSION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(\+[0-9A-Za-z-]+(\.[0-9A-Za-z-]+)*)?$",
    )
    .unwrap()
});

fn read(path: &Path) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|e| format!("Cannot read {}: {e}", path.display()))
}

/// Write `unifork-<version>-linux-<arch>.tar.gz` into `out_dir` and return its path.
///
/// The archive is byte-for-byte reproducible for the same inputs and `epoch`.
pub fn package(
    root: &Path,
    version: &str,
    target: &str,
    binary: &Path,
    out_dir: &Path,
    epoch: i64,
) -> Result<PathBuf, String> {
    let arch = TARGETS
        .iter()
        .find(|(triple, _)| *triple == target)
        .map(|(_, arch)| *arch)
        .ok_or_else(|| format!("Unsupported release target: {target}"))?;
    if !VERSION.is_match(version) {
        return Err(format!(
            "Expected a stable SemVer without a v prefix: {version}"
        ));
    }
    let mtime = u64::try_from(epoch).map_err(|_| "SOURCE_DATE_EPOCH must be nonnegative")?;
    let binary_bytes = if binary.is_file() {
        read(binary)?
    } else {
        Vec::new()
    };
    if binary_bytes.is_empty() {
        return Err("Expected a nonempty binary file".into());
    }

    // Alphabetical, the order the archive stores them in.
    let entries = [
        ("LICENSE", 0o644, read(&root.join("LICENSE"))?),
        ("README.md", 0o644, read(&root.join("README.md"))?),
        ("unifork", 0o755, binary_bytes),
        (
            "unifork.env.example",
            0o644,
            read(&root.join(".env.example"))?,
        ),
        (
            "unifork.service",
            0o644,
            read(&root.join("packaging/unifork.service"))?,
        ),
    ];

    fs::create_dir_all(out_dir).map_err(|e| format!("Cannot create {}: {e}", out_dir.display()))?;
    let io = |e: std::io::Error| format!("Cannot write the release archive: {e}");
    // Dropped (and deleted) on any error before `persist`.
    let mut temp = tempfile::Builder::new()
        .prefix(".unifork-release.")
        .tempfile_in(out_dir)
        .map_err(io)?;
    {
        let gzip = flate2::GzBuilder::new().mtime(0).write(
            BufWriter::new(temp.as_file_mut()),
            flate2::Compression::default(),
        );
        let mut tar = tar::Builder::new(gzip);
        for (name, mode, data) in &entries {
            let mut header = tar::Header::new_ustar();
            header.set_size(data.len() as u64);
            header.set_mode(*mode);
            header.set_mtime(mtime);
            header.set_uid(0);
            header.set_gid(0);
            header.set_entry_type(tar::EntryType::Regular);
            tar.append_data(&mut header, name, data.as_slice())
                .map_err(io)?;
        }
        let mut writer = tar.into_inner().map_err(io)?.finish().map_err(io)?;
        writer.flush().map_err(io)?;
    }
    temp.as_file()
        .set_permissions(fs::Permissions::from_mode(0o644))
        .map_err(io)?;
    let archive = out_dir.join(format!("unifork-{version}-linux-{arch}.tar.gz"));
    temp.persist(&archive).map_err(|e| io(e.error))?;
    Ok(archive)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::fs;
    use std::io::Read;
    use std::os::unix::fs::PermissionsExt;
    use std::sync::LazyLock;

    use regex::Regex;

    const EPOCH: i64 = 1712345678;

    fn root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .to_path_buf()
    }

    fn set_mtime(path: &Path, secs: i64) {
        let time = std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs as u64);
        fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(time)
            .unwrap();
    }

    #[test]
    fn release_archive_is_reproducible() {
        let expected_modes = [
            ("LICENSE", 0o644),
            ("README.md", 0o644),
            ("unifork", 0o755),
            ("unifork.env.example", 0o644),
            ("unifork.service", 0o644),
        ];
        let binary_bytes = b"dummy unifork binary\n";
        let work = tempfile::tempdir().unwrap();
        let binary = work.path().join("dummy binary");
        fs::write(&binary, binary_bytes).unwrap();
        for arch in ["x86_64", "aarch64"] {
            let mut archives = Vec::new();
            for run in 0..2u32 {
                fs::set_permissions(
                    &binary,
                    fs::Permissions::from_mode([0o600, 0o755][run as usize]),
                )
                .unwrap();
                set_mtime(&binary, EPOCH + i64::from(run));
                let out_dir = work.path().join(format!("output {arch} {run}"));
                let path = package(
                    &root(),
                    "1.2.3",
                    &format!("{arch}-unknown-linux-musl"),
                    &binary,
                    &out_dir,
                    EPOCH,
                )
                .unwrap();
                let expected = out_dir.join(format!("unifork-1.2.3-linux-{arch}.tar.gz"));
                assert_eq!(path, expected);
                archives.push(expected);
            }
            let first = fs::read(&archives[0]).unwrap();
            assert_eq!(first, fs::read(&archives[1]).unwrap());

            let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(first.as_slice()));
            let mut seen = Vec::new();
            let mut contents = BTreeMap::new();
            for entry in tar.entries().unwrap() {
                let mut entry = entry.unwrap();
                let name = entry.path().unwrap().to_string_lossy().into_owned();
                assert!(entry.header().entry_type().is_file(), "{name}");
                let mode = entry.header().mode().unwrap();
                let want = expected_modes.iter().find(|(n, _)| *n == name).unwrap().1;
                assert_eq!(mode, want, "{name}");
                assert_eq!(
                    (entry.header().uid().unwrap(), entry.header().gid().unwrap()),
                    (0, 0)
                );
                assert_eq!(entry.header().mtime().unwrap(), EPOCH as u64);
                let mut data = Vec::new();
                entry.read_to_end(&mut data).unwrap();
                contents.insert(name.clone(), data);
                seen.push(name);
            }
            let names: Vec<_> = expected_modes
                .iter()
                .map(|(n, _)| (*n).to_string())
                .collect();
            assert_eq!(seen, names);
            assert_eq!(contents["unifork"], binary_bytes);
            assert_eq!(
                contents["unifork.env.example"],
                fs::read(root().join(".env.example")).unwrap()
            );
        }
    }

    fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                rust_files(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(path);
            }
        }
    }

    #[test]
    fn example_environment_matches_source() {
        // std::env::var, the local `var` helpers around it, and
        // `renamed_var` / `renamed_path` by its current name.
        static SOURCE: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r#"\b(?:renamed_(?:var|path)|var(?:_os)?)\s*\(\s*"(UNIFORK_[A-Z0-9_]+)""#)
                .unwrap()
        });
        static ASSIGNED: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"(?m)^#?(UNIFORK_[A-Z0-9_]+)=").unwrap());
        let mut files = Vec::new();
        rust_files(&root().join("src"), &mut files);
        assert!(!files.is_empty());
        let mut source_vars = std::collections::BTreeSet::new();
        for file in files {
            let text = fs::read_to_string(file).unwrap();
            source_vars.extend(SOURCE.captures_iter(&text).map(|c| c[1].to_string()));
        }
        let example = fs::read_to_string(root().join(".env.example")).unwrap();
        let mut assignments: Vec<String> = ASSIGNED
            .captures_iter(&example)
            .map(|c| c[1].to_string())
            .collect();
        assignments.sort();
        let source_vars: Vec<String> = source_vars.into_iter().collect();
        assert_eq!(assignments, source_vars);
    }

    #[test]
    fn package_refuses_bad_input_without_leftovers() {
        let work = tempfile::tempdir().unwrap();
        let binary = work.path().join("unifork");
        let empty = work.path().join("empty");
        fs::write(&binary, b"binary").unwrap();
        fs::write(&empty, b"").unwrap();
        let good = "x86_64-unknown-linux-musl";
        let cases: [(&str, &str, &Path, i64, &str); 4] = [
            ("1.2.3", good, &empty, 0, "Expected a nonempty binary file"),
            (
                "1.2.3",
                good,
                &binary,
                -1,
                "SOURCE_DATE_EPOCH must be nonnegative",
            ),
            (
                "1.2.3",
                "x86_64-unknown-linux-gnu",
                &binary,
                0,
                "Unsupported release target",
            ),
            ("v1.2.3", good, &binary, 0, "Expected a stable SemVer"),
        ];
        for (i, (version, target, bin, epoch, message)) in cases.into_iter().enumerate() {
            let out_dir = work.path().join(format!("out{i}"));
            let error = package(&root(), version, target, bin, &out_dir, epoch).unwrap_err();
            assert!(error.contains(message), "{error}");
            assert_eq!(
                fs::read_dir(&out_dir).map_or(0, Iterator::count),
                0,
                "{message}"
            );
        }
    }
}
