"""Prepare and validate UniFork's stable release metadata."""

import argparse
import json
import re
import tomllib
from datetime import datetime, timezone
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
CHANGELOG = Path("CHANGELOG.md")
SEMVER = re.compile(r"(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)")
MANIFEST = Path("Cargo.toml")
CARGO_LOCK = Path("Cargo.lock")
PACKAGE = Path("ui/package.json")
NPM_LOCK = Path("ui/package-lock.json")


def version_parts(version):
    if not isinstance(version, str) or not SEMVER.fullmatch(version):
        raise ValueError(f"Expected a stable version (X.Y.Z), got {version!r}")
    return tuple(map(int, version.split(".")))


def read_metadata(root):
    files = {
        path: (root / path).read_text(encoding="utf-8")
        for path in (MANIFEST, CARGO_LOCK, PACKAGE, NPM_LOCK)
    }
    manifest = tomllib.loads(files[MANIFEST])
    packages = tomllib.loads(files[CARGO_LOCK])["package"]
    locked, = [pkg for pkg in packages if pkg["name"] == "unifork" and "source" not in pkg]
    package = json.loads(files[PACKAGE])
    npm_lock = json.loads(files[NPM_LOCK])
    version = manifest["package"]["version"]
    version_parts(version)
    if any(v != version for v in (locked["version"], package["version"],
                                  npm_lock["version"], npm_lock["packages"][""]["version"])):
        raise ValueError("Versions disagree across Cargo.toml, Cargo.lock and the UI manifests")
    return version, files, package, npm_lock


def section(text, label):
    heading = re.compile(rf"^## \[{re.escape(label)}\](?: - \d{{4}}-\d{{2}}-\d{{2}})?[ \t]*$", re.M)
    matches = list(heading.finditer(text))
    if len(matches) > 1:
        raise ValueError(f"Duplicate changelog section for {label}")
    if not matches:
        return None
    match, = matches
    # Link definitions remain at the bottom of the changelog.
    tail = text[match.end():]
    boundary = re.search(r"^(?:## |\[[^\]\n]+\]: )", tail, re.M)
    end = match.end() + boundary.start() if boundary else len(text)
    return match, end, text[match.end():end].strip()


def replace_version(text, section_start, current, version):
    pattern = rf'(^\[{section_start}\]\nname = "unifork"\nversion = "){re.escape(current)}"'
    result, count = re.subn(pattern, lambda match: f'{match[1]}{version}"', text, flags=re.M)
    if count != 1:
        raise ValueError("Could not locate the UniFork version line in the Cargo metadata")
    return result


def prepare(root, version, date):
    target = version_parts(version)
    current, files, package, npm_lock = read_metadata(root)
    if target < version_parts(current):
        raise ValueError("Release version must not go backwards")

    changelog = (root / CHANGELOG).read_text(encoding="utf-8")
    released = section(changelog, version)
    header = f"## [{version}] - {date}"
    if released:
        match, _, notes = released
        unreleased = section(changelog, "Unreleased")
        if version != current or not notes or (unreleased and unreleased[2]):
            raise ValueError(f"Changelog already has a section for {version}")
        # The first release already has its version and notes.
        if match[0] == f"## [{version}]":
            (root / CHANGELOG).write_text(
                changelog[:match.start()] + header + changelog[match.end():], encoding="utf-8"
            )
        return

    unreleased = section(changelog, "Unreleased")
    if not unreleased or not unreleased[2]:
        raise ValueError("Add release notes under ## [Unreleased]")
    match, end, notes = unreleased
    changelog = (
        changelog[:match.start()] + f"## [Unreleased]\n\n{header}\n\n{notes}\n\n" + changelog[end:]
    )
    changelog = changelog.rstrip() + "\n"
    if not re.search(rf"^\[{re.escape(version)}\]:", changelog, re.M):
        changelog += f"[{version}]: https://github.com/itwormz/unifork/releases/tag/v{version}\n"

    files[MANIFEST] = replace_version(files[MANIFEST], "package", current, version)
    files[CARGO_LOCK] = replace_version(files[CARGO_LOCK], r"\[package\]", current, version)
    package["version"] = npm_lock["version"] = npm_lock["packages"][""]["version"] = version
    files[PACKAGE] = json.dumps(package, indent=2, ensure_ascii=False) + "\n"
    files[NPM_LOCK] = json.dumps(npm_lock, indent=2, ensure_ascii=False) + "\n"
    files[CHANGELOG] = changelog
    for path, content in files.items():
        (root / path).write_text(content, encoding="utf-8")


def release_notes(root, version):
    version_parts(version)
    current, *_ = read_metadata(root)
    if current != version:
        raise ValueError(f"Expected tag v{current}, got v{version}")
    released = section((root / CHANGELOG).read_text(encoding="utf-8"), version)
    if not released or not released[2]:
        raise ValueError(f"Missing changelog notes for {version}")
    return released[2]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", choices=("prepare", "notes"))
    parser.add_argument("version")
    args = parser.parse_args()
    try:
        if args.command == "prepare":
            prepare(ROOT, args.version, datetime.now(timezone.utc).date())
        else:
            print(release_notes(ROOT, args.version))
    except ValueError as error:
        parser.exit(1, f"{error}\n")


if __name__ == "__main__":
    main()
