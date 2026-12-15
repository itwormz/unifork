#!/usr/bin/env bash

# Copyright (c) 2021-2026 community-scripts ORG
# Author: itwormz
# License: MIT | https://github.com/community-scripts/DevScripts/raw/main/LICENSE
# Source: https://github.com/itwormz/unifork

source /dev/stdin <<<"$FUNCTIONS_FILE_PATH"
color
verb_ip6
catch_errors
setting_up_container
network_check
update_os

fetch_and_deploy_gh_release "unifork" "itwormz/unifork" "prebuild" "latest" "/opt/unifork" "unifork-*-linux-$(arch_resolve x86_64 aarch64).tar.gz"

msg_info "Verifying UniFork"
if ! curl -fsSL --retry 3 -o /tmp/unifork.sums "https://github.com/itwormz/unifork/releases/download/v$(<~/.unifork)/SHA256SUMS"; then
  rm -f /opt/unifork/unifork
  msg_error "Could not download SHA256SUMS of UniFork $(<~/.unifork)"
  exit 1
fi
if ! awk -v name="unifork-$(<~/.unifork)-linux-$(arch_resolve x86_64 aarch64)" \
  '$2 == name {print $1 "  /opt/unifork/unifork"; found++} END {exit found != 1}' /tmp/unifork.sums >/tmp/unifork.sum; then
  rm -f /opt/unifork/unifork
  msg_error "SHA256SUMS of UniFork $(<~/.unifork) lists no checksum for its binary"
  exit 1
fi
if ! sha256sum --check --strict --status /tmp/unifork.sum; then
  rm -f /opt/unifork/unifork
  msg_error "The UniFork binary does not match SHA256SUMS of its release"
  exit 1
fi
rm -f /tmp/unifork.sums /tmp/unifork.sum
msg_ok "Verified UniFork"

msg_info "Configuring UniFork"
mkdir -p /etc/unifork
sed 's/^#UNIFORK_SETUP=1$/UNIFORK_SETUP=1/' /opt/unifork/unifork.env.example >/etc/unifork/unifork.env
chmod 600 /etc/unifork/unifork.env
msg_ok "Configured UniFork"

msg_info "Creating Service"
cat <<EOF >/etc/systemd/system/unifork.service
[Unit]
Description=UniFork
Wants=network-online.target
After=network-online.target

[Service]
User=root
ExecStart=/opt/unifork/unifork serve
EnvironmentFile=/etc/unifork/unifork.env
StateDirectory=unifork
StateDirectoryMode=0700
Restart=always
RestartSec=3
ProtectSystem=strict
ReadWritePaths=/opt/unifork
ProtectHome=true
PrivateTmp=true
NoNewPrivileges=true
CapabilityBoundingSet=
AmbientCapabilities=
RestrictAddressFamilies=AF_INET AF_INET6 AF_UNIX
LockPersonality=true
MemoryDenyWriteExecute=true
RestrictNamespaces=true
RestrictRealtime=true
SystemCallArchitectures=native
ProtectKernelTunables=true
ProtectKernelModules=true
ProtectKernelLogs=true
ProtectControlGroups=true
ProtectClock=true
ProtectHostname=true
UMask=0077

[Install]
WantedBy=multi-user.target
EOF
systemctl enable -q --now unifork
msg_ok "Created Service"

motd_ssh
customize
cleanup_lxc
