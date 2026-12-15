#!/usr/bin/env bash
_CS_DEFAULT_URL="https://raw.githubusercontent.com/itwormz/unifork/main/proxmox"
_cs_boot="${COMMUNITY_SCRIPTS_CORE_DIR:-$(dirname "${BASH_SOURCE[0]}")/../../core}/core/build.func"
source "$_cs_boot" 2>/dev/null || source <(curl -fsSL "${COMMUNITY_SCRIPTS_CORE_URL:-https://raw.githubusercontent.com/community-scripts/core/main}/core/build.func")

# Copyright (c) 2021-2026 community-scripts ORG
# Author: itwormz
# License: MIT | https://github.com/community-scripts/DevScripts/raw/main/LICENSE
# Source: https://github.com/itwormz/unifork

APP="UniFork"
var_tags="${var_tags:-network;unifi}"
var_cpu="${var_cpu:-1}"
var_ram="${var_ram:-256}"
var_disk="${var_disk:-2}"
var_os="${var_os:-debian}"
var_version="${var_version:-13}"
var_unprivileged="${var_unprivileged:-1}"

# The engine draws headers only for catalog apps; seed its cache with ours.
_cs_header="$(declare -f community_scripts_dir >/dev/null 2>&1 && community_scripts_dir || echo /usr/local/community-scripts)/headers/ct/unifork"
_cs_banner="$(_cs_fetch_text "headers/ct/unifork" 2>/dev/null)" || true
if [[ -n "$_cs_banner" ]]; then
  mkdir -p "${_cs_header%/*}" 2>/dev/null && printf '%s\n' "$_cs_banner" >"$_cs_header" 2>/dev/null || true
fi

header_info "$APP"
variables
color
catch_errors

function update_script() {
  header_info
  check_container_storage
  check_container_resources

  if [[ ! -d /opt/unifork ]]; then
    msg_error "No UniFork Installation Found!"
    exit
  fi

  # UniFork can update itself from its interface; start from the version it runs.
  if [[ -x /opt/unifork/unifork ]] && UNIFORK_VERSION=$(/opt/unifork/unifork --version 2>/dev/null); then
    awk '{print $2}' <<<"$UNIFORK_VERSION" >~/.unifork
  fi

  if check_for_gh_release "unifork" "itwormz/unifork"; then
    msg_info "Stopping Service"
    systemctl stop unifork
    msg_ok "Stopped Service"

    CLEAN_INSTALL=1 fetch_and_deploy_gh_release "unifork" "itwormz/unifork" "prebuild" "latest" "/opt/unifork" "unifork-*-linux-$(arch_resolve x86_64 aarch64).tar.gz"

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

    msg_info "Starting Service"
    systemctl start unifork
    msg_ok "Started Service"
    msg_ok "Updated successfully!"
  fi
  exit
}

start
build_container
description

msg_ok "Completed successfully!\n"
echo -e "${CREATING}${GN}${APP} setup has been successfully initialized!${CL}"
echo -e "${INFO}${YW}Access it using the following URL:${CL}"
echo -e "${GATEWAY}${BGN}https://${IP}:4188/setup${CL}"
