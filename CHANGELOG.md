# Changelog

All notable changes to UniFork will be documented here.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project follows [Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added

- UniFork follows rules changed outside it, by hand or by another UniFork: an edited rule is taken into UniFork (a draft keeps only what it changed itself, and a draft the router already carries is taken as applied), a deleted rule turns its destination off, a new rule is imported. Each is written to the journal once.
- A hand edit of the addresses UniFork tracks by domains or a list waits for a choice: the map marks the destination, the top bar counts what needs a decision, and the destination overview tells both lists with two choices, to keep the router's addresses as a fixed list or to write the tracked ones back. Until then the router's list stands.
- Overlap warnings: when two destinations send the same devices' traffic for the same addresses through different exits, the map marks both, the destination overview shows who, what and where it is likely to go, and the plan warns before applying. UniFi does not document which rule wins, so the forecast follows the observed order (a device rule over a network rule, addresses over domains) and says so; for equal rules it says the router decides. Each new overlap of applied rules is written to the journal once.

### Changed

- English is the default language: the interface opens in Russian only for a Russian browser, and the server writes its journal, logs, plan titles and messages in English. The journal is shown in the interface's language; entries written before this release keep their Russian text.
- The gateway settings are named after the controller: `UNIFORK_URL` is now `UNIFORK_CONTROLLER_URL`, `UNIFORK_TOKEN` is `UNIFORK_CONTROLLER_API_KEY` and `UNIFORK_CA_FILE` is `UNIFORK_CONTROLLER_CA_FILE`. The old names still work and log a warning.
- The UniFork device in router settings is picked in one field that filters the list as you type, by name, IP or MAC.
- Dependencies are updated to their latest compatible releases, among them the DNS resolver (hickory 0.26), the Svelte and Vite toolchain and the Docker base images.
- TLS, hashes and randomness come from aws-lc-rs instead of ring, and connections offer the post-quantum key exchange X25519MLKEM768 first; servers without it fall back to X25519.

### Fixed

- On the map, the trash of a link lies above all the lines and shows on one link at a time; pointing at it lights that link in red and fades the rest, and its tooltip names both ends, so it is plain which link it removes.
- A discard the router refuses names the destinations and says what to do: the router already runs those drafts, so applying them only records them in UniFork.
- Checking the IP of one VPN right after another no longer shows the previous VPN's address.
- Long lists in the destination and group overviews (domains, networks, devices) show one item per line and fold after five, instead of a cut-off single line.

## [0.0.2] - 2026-12-12

### Added

- Search in the UniFork device list in router settings.

### Fixed

- Saving a domain or list destination fetches its addresses at once, so the change can be applied right away instead of waiting up to 30 seconds as "addresses not obtained".
- The Changes panel keeps its Apply button when it is opened from a settings form.

## [0.0.1] - 2026-12-12

### Added

- Interactive UniFi routing map with device groups, destinations, and WAN and VPN exits.
- Import of existing routes, editable drafts, and an apply plan that checks for conflicting router changes.
- Scheduled DNS and HTTPS list refreshes with previews, history, and rollback.
- WireGuard and OpenVPN client management, ordered VPN failover, Kill Switch, and exit IP checks.
- English and Russian interfaces, light and dark themes, an event journal, and copyable diagnostics.
- SQLite backups and restore, plus JSON settings export and import.
- Update notifications and optional verified self-updates on writable systemd installations.
- Docker images and Linux systemd release archives for x86_64 and ARM64.
- Built-in HTTPS with a self-signed certificate, and trust in the gateway by its certificate fingerprint.

[0.0.1]: https://github.com/itwormz/unifork/releases/tag/v0.0.1
[0.0.2]: https://github.com/itwormz/unifork/releases/tag/v0.0.2
