<p align="center">
  <img src="assets/brand/unifork/logo.svg" width="144" alt="UniFork logo">
</p>

<h1 align="center">UniFork</h1>

<p align="center">
  <b>Visual routing between VPNs for UniFi gateways</b>
</p>

<p align="center">

🇬🇧 **English** · 🇷🇺 [Русский](README.ru.md)

[![Latest release](https://img.shields.io/github/v/release/itwormz/unifork?sort=semver&label=release&color=626bdf&logo=github)](https://github.com/itwormz/unifork/releases)
[![Tests](https://github.com/itwormz/unifork/actions/workflows/tests.yml/badge.svg)](https://github.com/itwormz/unifork/actions/workflows/tests.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-2ea44f)](LICENSE)
[![Rust](https://img.shields.io/badge/Rust-dea584?logo=rust&logoColor=white)](Cargo.toml)
[![Svelte 5](https://img.shields.io/badge/Svelte-5-ff3e00?logo=svelte&logoColor=white)](ui/package.json)
[![Docker image](https://img.shields.io/badge/docker-ghcr.io%2Fitwormz%2Funifork-2496ED?logo=docker&logoColor=white)](https://github.com/itwormz/unifork/pkgs/container/unifork)

</p>

UniFork shows on one map which devices go to which destinations and through which exit: WAN or one of your VPNs. You change routes there, and UniFork writes them to the gateway as UniFi policy-based routes. Domains and address lists are resolved by UniFork itself, so routing by domain does not depend on UniFi DNS.

**💜 Support development**

[![Sponsor on GitHub](https://img.shields.io/badge/Sponsor%20on%20GitHub-ea4aaa?logo=githubsponsors&logoColor=white)](https://github.com/sponsors/itwormz)
[![Donate with crypto](https://img.shields.io/badge/Donate%20with%20crypto-5b5bd6)](https://nowpayments.io/donation/itworm)

![Adding a destination on the routing map and applying it](docs/screenshots/demo.gif)

## ✨ Features

- 🗺️ **Routing map.** Device groups, destinations and WAN and VPN exits on one screen. Existing UniFi routes are imported on first start.
- 🌐 **Domains and lists without UniFi DNS.** UniFork resolves domains with the resolvers you choose and downloads address lists by HTTPS link. Addresses follow DNS record lifetimes, sharp changes are held for review, and every version can be rolled back.
- 🔐 **VPN exits.** WireGuard and OpenVPN clients, failover across several exits in your order, Kill Switch, and a public IP check of each exit.
- 📝 **Changes under review.** Edits stay drafts until **Apply**. The apply plan lists every router change and stops if someone changed the same rules in UniFi.
- 🔁 **Changes made in UniFi.** Rules edited, deleted or added in UniFi are taken into UniFork. If someone edits by hand the addresses UniFork tracks, UniFork asks whether to keep them or write the tracked ones back.
- ⚠️ **Overlap warnings.** When two destinations send the same devices to the same addresses through different exits, the map and the apply plan say so.
- 💾 **Backups.** Scheduled backups and backups before Apply, updates and restore. Settings export and import between installations.
- 🔄 **Updates.** Notices about new releases. A systemd installation can update itself after checking the release signature.
- 🌍 English and Russian (the browser language by default), light and dark themes.

<details>
<summary>📸 More screenshots</summary>

![Routing map](docs/screenshots/map-dark.png)
![Routing map in light mode](docs/screenshots/map-light.png)
![Data settings](docs/screenshots/settings-data.png)

</details>

## 📋 Requirements

- A UniFi gateway and an API key from UniFi Network.
- Linux on x86_64 or ARM64 with Docker Compose 2.30 or later, or with systemd.

## 🚀 Quick start

1. In UniFi Network, open **Settings → Control Plane → Integrations** and create an API key.
2. Create a hash of your UniFork password. The command asks for the password twice and prints the hash:

   ```sh
   docker run --rm -it ghcr.io/itwormz/unifork:latest hash-password
   ```

3. Create `unifork.env` with three values:

   ```sh
   UNIFORK_CONTROLLER_URL=https://192.0.2.1
   UNIFORK_CONTROLLER_API_KEY=your-api-key
   UNIFORK_ADMIN_PASSWORD_HASH='$argon2id$v=19$m=19456,t=2,p=1$…'
   ```

   Keep the hash in single quotes: Docker Compose reads each `$` outside them as a variable, warns that `argon2id`, `v` and `m` are not set, and drops those parts. The same applies when Komodo, Portainer or a similar tool passes the values to Compose through `.env`: quote the hash and use `env_file: .env`.

4. Start UniFork with the [Docker Compose file](#-docker) below: `docker compose up -d`.
5. Open `https://<host>:4188` and sign in as `admin`. If UniFi presents a self-signed certificate, verify the displayed fingerprint and confirm it in UniFork.

With `UNIFORK_TLS=off`, verify the fingerprint printed in the service logs and set `UNIFORK_CONTROLLER_FINGERPRINT` in the environment.

## 📦 Installation

### 🐳 Docker

```yaml
services:
  unifork:
    image: ghcr.io/itwormz/unifork:latest
    env_file: unifork.env
    network_mode: host
    volumes:
      - unifork-data:/var/lib/unifork
    read_only: true
    cap_drop: [ALL]
    security_opt: [no-new-privileges:true]
    restart: unless-stopped

volumes:
  unifork-data:
```

Update with `docker compose pull && docker compose up -d`.

Releases are also on Docker Hub as `itwormz/unifork`, the same signed image as on GHCR.

#### Data in a host folder

UniFork runs as uid 65532. If Docker creates the host folder, the folder belongs to root, and UniFork stops at startup with a hint. Give the folder to UniFork:

```sh
sudo chown -R 65532:65532 /srv/unifork
```

Or create the folder as your own user and add `user: "<uid>:<gid>"` from `id -u` and `id -g` to the service. In both cases, mount the folder instead of the volume: `- /srv/unifork:/var/lib/unifork`.

### 🖥️ Proxmox VE

Run as root in the Proxmox node shell:

```bash
bash -c "$(curl -fsSL https://raw.githubusercontent.com/itwormz/unifork/main/proxmox/ct/unifork.sh)"
```

The installer uses the [community-scripts](https://community-scripts.org) engine, with the same menus as the Proxmox VE Helper-Scripts. **Default** creates a Debian 13 container with DHCP. **Advanced** lets you set the storage, bridge, VLAN, static IPv4, DNS, CPU, RAM and disk size.

The engine asks once per Proxmox host whether to send anonymous install diagnostics to community-scripts. The answer is stored in `/usr/local/community-scripts/diagnostics`.

After installation, open `https://<container-IP>:4188/setup`.

- Settings: `/etc/unifork/unifork.env`. After editing, run `systemctl restart unifork`.
- Data: `/var/lib/unifork`.
- Updates: in the UniFork interface, or run `update` inside the container.

### 🐧 Linux with systemd

Download `unifork-<version>-linux-<x86_64|aarch64>.tar.gz` from [Releases](https://github.com/itwormz/unifork/releases), then generate the password hash and put it with the other values into `/etc/unifork/unifork.env`:

```sh
sudo useradd --system --user-group --no-create-home --shell /usr/sbin/nologin unifork
sudo install -d -m 0755 /opt/unifork /etc/unifork
sudo tar -xzf unifork-*-linux-*.tar.gz -C /opt/unifork --no-same-owner
sudo install -m 0600 /opt/unifork/unifork.env.example /etc/unifork/unifork.env
sudo install -m 0644 /opt/unifork/unifork.service /etc/systemd/system/
/opt/unifork/unifork hash-password
sudoedit /etc/unifork/unifork.env
sudo systemctl daemon-reload
sudo systemctl enable --now unifork
journalctl -u unifork
```

To let UniFork install updates itself, give the service user the program directory: `sudo chown unifork:unifork /opt/unifork /opt/unifork/unifork`. Otherwise UniFork only notifies about new releases. See [updates](docs/updates.md).

## ⚙️ Configuration

UniFork reads its settings from environment variables: `unifork.env` for Docker, `/etc/unifork/unifork.env` for systemd and Proxmox.

| Variable | Default | Purpose |
| --- | --- | --- |
| `UNIFORK_CONTROLLER_URL` | required | Gateway address, `https://` only. |
| `UNIFORK_CONTROLLER_API_KEY` | required | UniFi API key. |
| `UNIFORK_ADMIN_PASSWORD_HASH` | required | Hash of the sign-in password from `unifork hash-password`. The password needs at least 12 characters. |
| `UNIFORK_CONTROLLER_FINGERPRINT` | — | SHA-256 fingerprint of the gateway's self-signed certificate. UniFork logs the value to set. |
| `UNIFORK_SITE` | `default` | UniFi site. |
| `UNIFORK_ADMIN_USER` | `admin` | Sign-in name. |
| `UNIFORK_BIND` | `0.0.0.0:4188` | Listen address and port. |
| `UNIFORK_TLS` | `on` | `off` serves plain HTTP for a reverse proxy that terminates TLS. |
| `UNIFORK_TLS_CERT`, `UNIFORK_TLS_KEY` | — | Your own PEM certificate and key instead of the self-signed one. |
| `UNIFORK_CONTROLLER_CA_FILE` | — | PEM CA that signed the gateway certificate, instead of the fingerprint. |
| `UNIFORK_DATA_DIR` | `/var/lib/unifork` | Database, backups, session key and certificate. |

Before 0.0.3 the gateway variables were named `UNIFORK_URL`, `UNIFORK_TOKEN` and `UNIFORK_CA_FILE`. The old names still work and log a warning.

## 🔒 Security

- Create a separate UniFi account for the API key with only the permissions UniFork needs.
- UniFork serves HTTPS itself, verifies the gateway certificate, and keeps the session key and its own certificate private to the service user.
- No telemetry. Besides the gateway, UniFork reaches only DNS, your list links, `ifconfig.co` for exit IP checks and GitHub for update checks, which can be turned off.
- Report vulnerabilities privately as described in the [security policy](SECURITY.md).

## 🧩 Compatibility

See the [UniFi compatibility report](docs/compatibility.md).

## 🛠️ Development

### Technologies

| Part | Technologies |
| --- | --- |
| Server | Rust, Tokio, axum |
| Storage | SQLite (rusqlite) with built-in backups |
| Network | reqwest and rustls for the UniFi API and lists, hickory-resolver for domains |
| Updates | sigstore-verify checks the GitHub attestation of a release before installing it |
| Interface | Svelte 5, TypeScript, Vite; embedded into the binary with rust-embed |
| Tests | cargo test, Vitest, Testing Library |

### Project structure

```text
.
├── src/
│   ├── model/      # routing types and validation, no other dependencies
│   ├── store/      # SQLite: drafts, applied state, backups
│   ├── fetch/      # DNS resolution and list download
│   ├── driver/     # router contract and the UniFi driver
│   ├── core/       # plan, apply, sync, failover, settings
│   └── web/        # HTTP server, sign-in, API v2, updates
├── ui/             # Svelte interface
├── tests/          # API tests against a fake router
├── xtask/          # release and packaging tasks: cargo xtask
├── proxmox/        # Proxmox VE installer in the community-scripts format
├── packaging/      # systemd unit
├── scripts/        # systemd installer, screenshots
└── docs/           # compatibility, updates, settings transfer
```

Build the UI with Node.js 26 or later, then the binary with a current Rust toolchain. Cargo embeds `ui/dist` into the binary.

```sh
(cd ui && npm ci && npm run build)
cargo build --locked
```

For UI work, set the required variables, run the backend over plain HTTP on loopback, and start Vite, which proxies `/api` to it:

```sh
UNIFORK_BIND=127.0.0.1:4188 UNIFORK_TLS=off UNIFORK_DATA_DIR=.local/data cargo run -- serve
(cd ui && npm run dev)
```

Checks and conventions are in the [contribution guide](CONTRIBUTING.md). Please follow the [code of conduct](CODE_OF_CONDUCT.md).

## 📄 License

[MIT](LICENSE). UniFork is an independent project with no affiliation with Ubiquiti Inc. UniFi is a trademark of Ubiquiti Inc.
