#!/usr/bin/env bash
# Run from the UniFork checkout on a Proxmox VE node.
set -euo pipefail

if [[ $EUID != 0 ]] || ! command -v pct >/dev/null || ! command -v pveversion >/dev/null; then
    echo "Run as root on the Proxmox VE node." >&2
    exit 1
fi

configure_console() {
    local ct=$1
    pct exec "$ct" -- bash -es <<'GUEST'
test -x /opt/unifork/unifork

cat > /usr/local/bin/unifork-info <<'INFO'
#!/bin/sh
set -eu
. /etc/os-release
address=$(ip -4 -o address show dev eth0 scope global | awk 'NR == 1 {sub(/\/.*/, "", $4); print $4}')
if [ -t 1 ] && [ "${TERM:-dumb}" != dumb ] && [ -z "${NO_COLOR:-}" ]; then
    label='\033[33m'
    value='\033[1;32m'
    reset='\033[0m'
else
    label=''
    value=''
    reset=''
fi

printf '\nUniFork LXC Container\n'
printf '  %bProject%b   %bhttps://github.com/itwormz/unifork%b\n' "$label" "$reset" "$value" "$reset"
printf '  %bOS%b        %s\n' "$label" "$reset" "$PRETTY_NAME"
printf '  %bHostname%b  %s\n' "$label" "$reset" "$(hostname)"
printf '  %bIP%b        %s\n' "$label" "$reset" "${address:-waiting for DHCP}"
if [ -n "$address" ]; then
    printf '  %bWeb UI%b    %bhttps://%s:4188/%b\n' "$label" "$reset" "$value" "$address" "$reset"
fi
printf '  %bService%b   %s\n' "$label" "$reset" "$(systemctl is-active unifork || :)"
printf '  %bLogs%b      journalctl -u unifork -n 50\n' "$label" "$reset"
if [ -x /usr/local/bin/update ]; then
    printf '  %bUpdate%b    update\n' "$label" "$reset"
fi
printf '\n'
INFO
chmod 0755 /usr/local/bin/unifork-info

cat > /etc/profile.d/00-unifork-lxc.sh <<'PROFILE'
case $- in
    *i*) /usr/local/bin/unifork-info ;;
esac
PROFILE
chmod 0644 /etc/profile.d/00-unifork-lxc.sh

changed_gettys=()
for tty in 1 2; do
    dropin="/etc/systemd/system/container-getty@$tty.service.d"
    install -d -m 0755 "$dropin"
    config=$(cat <<'GETTY'
[Service]
ExecStart=
ExecStart=-/sbin/agetty --autologin root --noreset --noclear - ${TERM}
GETTY
    )
    if ! cmp -s "$dropin/unifork-console.conf" <(printf '%s\n' "$config"); then
        printf '%s\n' "$config" > "$dropin/unifork-console.conf"
        changed_gettys+=("container-getty@$tty.service")
    fi
done
if ((${#changed_gettys[@]})); then
    systemctl daemon-reload
    systemctl try-restart "${changed_gettys[@]}"
fi
GUEST
    pct exec "$ct" -- /usr/local/bin/unifork-info
}

if [[ $# == 2 && $1 == --configure-console && $2 =~ ^[1-9][0-9]*$ ]]; then
    configure_console "$2"
    exit
fi
if [[ $# != 0 && $# != 1 && $# != 3 && $# != 4 ]]; then
    echo "Usage: $0 [vMAJOR.MINOR.PATCH [ROOTFS_STORAGE BRIDGE [VLAN]]]" >&2
    echo "       $0 --configure-console CTID" >&2
    exit 2
fi

# begin check_network
ipv4_to_int() {
    local octet value=0 part
    [[ $1 =~ ^(0|[1-9][0-9]{0,2})\.(0|[1-9][0-9]{0,2})\.(0|[1-9][0-9]{0,2})\.(0|[1-9][0-9]{0,2})$ ]] || return 1
    for part in 1 2 3 4; do
        octet=${BASH_REMATCH[part]}
        ((octet <= 255)) || return 1
        value=$((value << 8 | octet))
    done
    printf '%s\n' "$value"
}

valid_ipv6() {
    local address=$1 head tail part group count=0 compressed=0
    local -a parts
    [[ $address == *:* ]] || return 1
    if [[ $address == *.* ]]; then
        ipv4_to_int "${address##*:}" > /dev/null || return 1
        address=${address%:*}:0:0
    fi
    head=$address tail=
    if [[ $address == *::* ]]; then
        head=${address%%::*} tail=${address#*::} compressed=1
        [[ $tail != *::* ]] || return 1
    fi
    for part in "$head" "$tail"; do
        [[ -n $part ]] || continue
        [[ $part != :* && $part != *: ]] || return 1
        IFS=: read -ra parts <<< "$part"
        for group in "${parts[@]}"; do
            [[ $group =~ ^[0-9A-Fa-f]{1,4}$ ]] || return 1
            count=$((count + 1))
        done
    done
    if ((compressed)); then
        ((count <= 7))
    else
        ((count == 8))
    fi
}

check_network() {
    local address=$1 gateway=$2 dns=$3 ip router prefix mask server
    local -a servers
    if [[ $address == dhcp ]]; then
        if [[ -n $gateway ]]; then
            echo "A static gateway requires a static IPv4 address." >&2
            return 1
        fi
    else
        prefix=${address#*/}
        if [[ $address != */* || ! $prefix =~ ^(0|[1-9][0-9]?)$ ]] || ((prefix > 32)) ||
           ! ip=$(ipv4_to_int "${address%%/*}") || ! router=$(ipv4_to_int "$gateway"); then
            echo "Enter a static IPv4 address in CIDR notation and a gateway on the same subnet." >&2
            return 1
        fi
        mask=$(((0xFFFFFFFF << (32 - prefix)) & 0xFFFFFFFF))
        if (((ip & mask) != (router & mask) || ip == router)); then
            echo "Enter a static IPv4 address in CIDR notation and a gateway on the same subnet." >&2
            return 1
        fi
    fi
    read -rd '' -a servers <<< "$dns" || true
    for server in ${servers[@]+"${servers[@]}"}; do
        if ipv4_to_int "$server" > /dev/null || valid_ipv6 "$server"; then
            continue
        fi
        echo "Enter valid DNS server addresses separated by spaces." >&2
        return 1
    done
}
# end check_network

latest_tag() {
    local url
    url=$(curl -fsSLI -o /dev/null -w '%{url_effective}' https://github.com/itwormz/unifork/releases/latest) &&
        printf '%s\n' "${url##*/}"
}

release=${1:-}
if [[ -z $release ]]; then
    release=$(latest_tag)
fi
if [[ ! $release =~ ^v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$ ]]; then
    echo "Select a published release tag in vMAJOR.MINOR.PATCH format." >&2
    exit 2
fi

storages=$(pvesm status --content rootdir | awk 'NR > 1 && $3 == "active" {print $1}')
if [[ -z $storages ]]; then
    echo "No active storage supports LXC root disks." >&2
    exit 1
fi

storage=${2:-${UNIFORK_STORAGE:-${storages%%$'\n'*}}}
bridge=${3:-${UNIFORK_BRIDGE:-vmbr0}}
vlan=${4:-${UNIFORK_VLAN:-}}
address=${UNIFORK_IP:-dhcp}
gateway=${UNIFORK_GATEWAY:-}
dns=${UNIFORK_DNS:-}
domain=${UNIFORK_SEARCH_DOMAIN:-}
hostname=${UNIFORK_HOSTNAME:-unifork}
cores=${UNIFORK_CORES:-1}
memory=${UNIFORK_MEMORY:-256}
disk=${UNIFORK_DISK:-2}
swap=${UNIFORK_SWAP:-128}
onboot=${UNIFORK_ONBOOT:-0}
template_storage=${UNIFORK_TEMPLATE_STORAGE:-local}

prompt() {
    local -n setting=$1
    local input
    read -r -p "$2 [${setting:-none}]: " input
    if [[ -n $input ]]; then setting=$input; fi
}

if [[ -t 0 && -t 1 && $# -le 1 ]]; then
    echo "UniFork $release · Proxmox VE"
    mode=default
    prompt mode "Install mode (default, advanced, cancel)"
    case "$mode" in
        default) ;;
        advanced)
            echo "Available storage: $(paste -sd ' ' <<< "$storages")"
            prompt hostname "Container hostname"
            prompt storage "Container storage"
            prompt template_storage "Template storage"
            prompt disk "Root disk (GiB)"
            prompt cores "CPU cores"
            prompt memory "RAM (MiB)"
            prompt swap "Swap (MiB)"
            prompt bridge "Network bridge"
            prompt vlan "VLAN tag"
            prompt address "IPv4 address (dhcp or CIDR)"
            if [[ $address != dhcp ]]; then prompt gateway "IPv4 gateway"; fi
            prompt dns "DNS servers (space separated)"
            prompt domain "DNS search domain"
            prompt onboot "Start at host boot (1 or 0)"
            ;;
        cancel) exit 0 ;;
        *) echo "Choose default, advanced or cancel." >&2; exit 2 ;;
    esac
fi

if ! grep -Fxq -- "$storage" <<< "$storages"; then
    echo "Invalid container storage: $storage" >&2
    exit 2
fi
if [[ ! $bridge =~ ^[[:alnum:]_.-]+$ || ! -d /sys/class/net/$bridge/bridge ]]; then
    echo "Invalid Linux bridge: $bridge" >&2
    exit 2
fi
if [[ ! $hostname =~ ^[a-zA-Z0-9][a-zA-Z0-9-]{0,62}$ || $hostname == *- ||
      ! $cores =~ ^[1-9][0-9]*$ || ! $memory =~ ^[1-9][0-9]*$ ||
      ! $disk =~ ^[1-9][0-9]*$ || ! $swap =~ ^(0|[1-9][0-9]*)$ ||
      ! $onboot =~ ^[01]$ ]]; then
    echo "Check hostname, CPU cores, RAM, swap, disk size and boot option." >&2
    exit 2
fi
network="name=eth0,bridge=$bridge,ip=$address,type=veth"
if [[ -n $vlan ]]; then
    if [[ ! $vlan =~ ^[1-9][0-9]{0,3}$ ]] || (( vlan > 4094 )); then
        echo "VLAN must be between 1 and 4094." >&2
        exit 2
    fi
    network+=",tag=$vlan"
fi
check_network "$address" "$gateway" "$dns" || exit 2
if [[ -n $gateway ]]; then network+=",gw=$gateway"; fi
options=(--hostname "$hostname" --cores "$cores" --memory "$memory" --swap "$swap"
    --rootfs "$storage:$disk" --net0 "$network" --onboot "$onboot")
if [[ -n $dns ]]; then options+=(--nameserver "$dns"); fi
if [[ -n $domain ]]; then options+=(--searchdomain "$domain"); fi

printf 'Container: %s | Start at host boot: %s\n' "$hostname" "$onboot"
printf 'Storage: %s (%s GiB) | Templates: %s | CPU: %s | RAM: %s MiB | Swap: %s MiB\n' \
    "$storage" "$disk" "$template_storage" "$cores" "$memory" "$swap"
printf 'Network: %s\n' "$network"
printf 'DNS: %s | Search domain: %s\n' "${dns:-inherited}" "${domain:-inherited}"
if [[ -t 0 && -t 1 && $# -le 1 ]]; then
    proceed=no
    prompt proceed "Create container (yes or no)"
    [[ $proceed == yes ]] || exit 0
fi

installer=${UNIFORK_SYSTEMD_INSTALLER:-}
if [[ -z $installer && -n ${BASH_SOURCE[0]:-} ]]; then
    installer=$(dirname -- "${BASH_SOURCE[0]}")/install-systemd.sh
fi
if [[ ! -r $installer ]]; then
    installer=$(mktemp)
    trap 'rm -f -- "$installer"' EXIT
    curl -fsSL https://raw.githubusercontent.com/itwormz/unifork/main/scripts/install-systemd.sh -o "$installer"
fi

arch=$(dpkg --print-architecture)
template=$(pveam list "$template_storage" | awk -v arch="$arch" '$1 ~ ("/debian-13-standard_.*_" arch "\\.tar\\.") {print $1}' | sort -V | tail -n 1)
if [[ -z $template ]]; then
    pveam update
    template=$(pveam available --section system | awk -v arch="$arch" '$2 ~ ("^debian-13-standard_.*_" arch "\\.tar\\.") {print $2}' | sort -V | tail -n 1)
    if [[ -z $template ]]; then
        echo "No Debian 13 template found for $arch." >&2
        exit 1
    fi
    pveam download "$template_storage" "$template"
    template="$template_storage:vztmpl/$template"
fi

ct=$(pvesh get /cluster/nextid)
echo "Creating UniFork CT $ct on $storage..."
pct create "$ct" "$template" "${options[@]}" --unprivileged 1 --tags unifork
trap 'echo "Installation failed. Inspect the new container with: pct config $ct" >&2' ERR
pct start "$ct"
pct exec "$ct" -- timeout 60 bash -c '
    until ip -4 route show default | grep -q . && getent ahostsv4 deb.debian.org >/dev/null; do
        sleep 1
    done
'
pct exec "$ct" -- bash -ec 'apt-get -o APT::Update::Error-Mode=any -o Acquire::Retries=3 update -qq
    DEBIAN_FRONTEND=noninteractive apt-get install -y -qq ca-certificates curl'
pct exec "$ct" -- bash -s -- "$release" < "$installer"
pct push "$ct" "$installer" /usr/local/bin/update --perms 0755
configure_console "$ct"
echo "UniFork installed in CT $ct. Open its console with: pct enter $ct"
if [[ -t 0 && -t 1 && ${UNIFORK_ENTER:-1} != 0 ]]; then
    echo "Entering CT $ct. Type exit to return to the Proxmox host."
    pct enter "$ct"
fi
