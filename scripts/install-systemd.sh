#!/usr/bin/env bash
# Install an official UniFork release inside an existing Debian LXC.
set -euo pipefail

if [[ $EUID != 0 || ! -d /run/systemd/system ]]; then
    echo "Run as root inside a running systemd container." >&2
    exit 1
fi

if [[ ${0##*/} == update ]]; then
    if [[ $# != 0 ]]; then
        echo "Usage: update" >&2
        exit 2
    fi
elif [[ $# != 1 ]]; then
    echo "Usage: sudo bash $0 vMAJOR.MINOR.PATCH" >&2
    exit 2
fi

exec 9>/run/lock/unifork-install.lock
if ! flock -n 9; then
    echo "A UniFork installation or update is already running." >&2
    exit 1
fi

tag=${1:-}
version_pattern='^v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$'
latest_tag() {
    local url
    url=$(curl -fsSLI -o /dev/null -w '%{url_effective}' https://github.com/itwormz/unifork/releases/latest) &&
        printf '%s\n' "${url##*/}"
}
install -d -o root -g root -m 0755 /etc/unifork
pending=/etc/unifork/.pending-release
start_setup=0
if [[ -f $pending ]]; then
    read -r tag start_setup < "$pending"
    echo "Resuming UniFork installation of $tag..."
elif [[ ${0##*/} == update ]]; then
    tag=$(latest_tag)
    if [[ ! $tag =~ $version_pattern || ! -x /opt/unifork/unifork ]]; then
        echo "Could not identify the latest stable release or the installed UniFork binary." >&2
        exit 1
    fi
    if ! version=$(runuser -u unifork -- /opt/unifork/unifork --version); then
        echo "Could not read the installed UniFork version as its service user." >&2
        exit 1
    fi
    read -r _ installed _ <<< "$version"
    if [[ ! v$installed =~ $version_pattern ]]; then
        echo "Could not identify the installed UniFork version." >&2
        exit 1
    fi
    if dpkg --compare-versions "$installed" ge "${tag#v}"; then
        echo "UniFork v$installed is up to date (latest stable release: $tag)."
        exit 0
    fi
    echo "Updating UniFork v$installed to $tag..."
fi
if [[ ! $tag =~ $version_pattern ]]; then
    echo "Select a published release tag in vMAJOR.MINOR.PATCH format." >&2
    exit 2
fi

case "$(uname -m)" in
    x86_64|aarch64) arch=$(uname -m) ;;
    *) echo "Unsupported CPU architecture." >&2; exit 1 ;;
esac
asset="unifork-${tag#v}-linux-$arch.tar.gz"
release="https://github.com/itwormz/unifork/releases/download/$tag"
work=$(mktemp -d)
stage=
trap 'rm -rf -- "$work"; if [[ -n $stage ]]; then rm -rf -- "$stage"; fi' EXIT

cd "$work"
curl --fail --silent --show-error --location --output SHA256SUMS "$release/SHA256SUMS"
curl --fail --silent --show-error --location --output "$asset" "$release/$asset"
awk -v asset="$asset" '$2 == asset || $2 == "*" asset {print; found++} END {exit found != 1}' SHA256SUMS > asset.sha256
sha256sum --check --strict asset.sha256
tar -xzf "$asset" --no-same-owner unifork unifork.service unifork.env.example
if [[ ! -e /etc/unifork/unifork.env ]] && grep -qx '#UNIFORK_SETUP=1' unifork.env.example; then
    start_setup=1
fi

if ! id unifork >/dev/null 2>&1; then
    useradd --system --user-group --no-create-home --shell /usr/sbin/nologin unifork
fi
if [[ ! -d /opt/unifork ]]; then
    install -d -o root -g root -m 0755 /opt/unifork
fi
owner=0
group=0
if [[ -e /opt/unifork/unifork ]]; then
    ownership=$(stat -Lc '%u %g' /opt/unifork/unifork)
    read -r owner group <<< "$ownership"
fi
stage=$(mktemp -d /opt/.unifork-install.XXXXXXXX)
install -o "$owner" -g "$group" -m 0755 unifork "$stage/unifork"
(umask 077; printf '%s %s\n' "$tag" "$start_setup" > "$pending.new")
mv -fT "$pending.new" "$pending"
mv -fT "$stage/unifork" /opt/unifork/unifork
install -m 0644 unifork.service /etc/systemd/system/unifork.service

systemctl daemon-reload
new_config=0
if [[ ! -e /etc/unifork/unifork.env ]]; then
    install -m 0600 unifork.env.example /etc/unifork/unifork.env
    new_config=1
fi
if [[ $start_setup == 1 ]]; then
    sed -i 's/^#UNIFORK_SETUP=1$/UNIFORK_SETUP=1/' /etc/unifork/unifork.env
    systemctl enable --now unifork
    echo "Open https://CONTAINER_IP:4188/setup."
elif [[ $new_config == 1 ]]; then
    echo "Generate the admin password hash with /opt/unifork/unifork hash-password."
    echo "Set the controller URL, API key and password hash in /etc/unifork/unifork.env."
    echo "Then run: systemctl enable --now unifork"
else
    systemctl try-restart unifork
    echo "Existing configuration preserved. An active UniFork service has been restarted."
fi
rm -f -- "$pending"
