#!/usr/bin/env bash
set -euo pipefail

if [[ $# != 4 ]]; then
    echo "Usage: $0 <version> <target-triple> <binary-path> <out-dir>" >&2
    exit 2
fi

version=$1
case "$2" in
    x86_64-unknown-linux-musl) arch=x86_64 ;;
    aarch64-unknown-linux-musl) arch=aarch64 ;;
    *) echo "Unsupported release target: $2" >&2; exit 2 ;;
esac
if [[ ! $version =~ ^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(\+[0-9A-Za-z-]+(\.[0-9A-Za-z-]+)*)?$ ]]; then
    echo "Expected a stable SemVer without a v prefix: $version" >&2
    exit 2
fi

root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
mkdir -p -- "$4"
archive="$4/unifork-$version-linux-$arch.tar.gz"
temp=$(mktemp "$4/.unifork-release.XXXXXXXX")
trap 'rm -f -- "$temp"' EXIT

python3 - "$root" "$3" "${SOURCE_DATE_EPOCH:-0}" <<'PYTHON' | gzip -n > "$temp"
import sys
import tarfile
from pathlib import Path

root = Path(sys.argv[1])
binary = Path(sys.argv[2])
mtime = int(sys.argv[3])
if mtime < 0:
    sys.exit("SOURCE_DATE_EPOCH must be nonnegative")
if not binary.is_file() or binary.stat().st_size == 0:
    sys.exit("Expected a nonempty binary file")

entries = {
    "LICENSE": root / "LICENSE",
    "README.md": root / "README.md",
    "unifork": binary,
    "unifork.env.example": root / ".env.example",
    "unifork.service": root / "packaging/unifork.service",
}
with tarfile.open(fileobj=sys.stdout.buffer, mode="w|", format=tarfile.USTAR_FORMAT) as archive:
    for name, path in sorted(entries.items()):
        with path.open("rb") as source:
            entry = tarfile.TarInfo(name)
            entry.size = path.stat().st_size
            entry.mode = 0o755 if name == "unifork" else 0o644
            entry.mtime = mtime
            archive.addfile(entry, source)
PYTHON

chmod 0644 "$temp"
mv -f -- "$temp" "$archive"
printf '%s\n' "$archive"
