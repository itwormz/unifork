# Changelog

All notable changes to UniFork will be documented here.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project follows [Semantic Versioning](https://semver.org/).

## [Unreleased]

## [0.0.8] - 2026-12-28

### Changed

- The update settings on the About screen and the automatic backups setting use the same switch, and its line is tall enough to tap on a phone.
- The buttons that show only an icon (the menu, closing a panel, removing a link, resetting a column's order, closing a hint on the map) are built the same way and show their name when you hover over them. Resetting a column's order and closing a map hint are larger to tap, the reset is drawn as an icon, and the close button of a panel is a little larger.
- The automatic backups settings and the device list of a group use the same checkboxes, fields and day picker as the rest of the interface. The checkbox that selects a whole network is easier to tap.
- Links and rows that open inside panels (more addresses or list items, the other destination, the objects a rule is used in, a version's details, a network in the device list) are built the same way. Links to more items and to the other destination use the accent colour of the theme, which is easier to read in the dark theme. The refresh presets have the shape of the other buttons and fade while the settings are saved.

### Fixed

- On a phone, a confirmation such as "Discard changes?" opens above the panel of an object instead of under it, and the keyboard goes back to the button that asked when it closes.
- On a phone, the top bar fits the screen: Cancel and Apply no longer push every screen sideways, and what does not fit moves to a second row.
- On a phone, Escape on the tabs of a panel no longer raises an error in the browser.
- Checkboxes, the hint icons beside field names, the links that show more items or open an object from a panel, and the links on the About screen are at least 24 px to tap, so they are easier to hit with a finger. Rows of checkboxes and these links are a few pixels further apart, and a checkbox stays by the first line of its words when they wrap.
- A message that appears while a confirmation is open shows inside it, instead of under the dimmed page where screen readers could not reach it.
- Short messages appear at the top of the screen, under the top bar, so they no longer cover the Save button of a panel on a phone, and on a phone they use the full width before they wrap.
- A list that opens from a field, such as the device list in the router settings, opens above the field when there is no room below it, instead of running off the screen.
- Escape in the list of decisions in the top bar closes only the list; the open panel of an object stays.
- On a phone, the menu of sections keeps the keyboard inside it while it is open, and screen readers no longer reach the page under it.
- On a phone, a message that appears while the panel of an object is open shows above the panel instead of under it.

### Refactored

- The interface takes its spacing from one 4px grid and its corners, shadows and text sizes from named tokens. Screens look the same, except that the screen title in the top bar is one pixel larger.

## [0.0.7] - 2026-12-27

### Changed

- Each release on GitHub lists its Docker images with the image index digest, and what each attached file is for.

### Security

- Updates installed from the interface are unpacked with tar 0.4.47, which refuses more kinds of malformed archives. UniFork already checks the GitHub attestation of an update before unpacking it, so there is nothing to do before upgrading.

## [0.0.6] - 2026-12-15

### Added

- `SHA256SUMS` also lists the `unifork` executable of each architecture.

### Changed

- The Proxmox VE installer runs on the community-scripts engine, with the whiptail menus of the Proxmox VE Helper-Scripts and a new install command. In new containers UniFork runs as root, as community-scripts requires, with the systemd hardening kept, and the console shows the community-scripts login message instead of the UniFork banner. Containers created by the old installer keep updating with `update`.

### Fixed

- When the data directory is not writable, for example a Docker host folder that Docker created as root, UniFork stops at startup with the user it runs as and how to fix the folder, instead of "unable to open database file".

## [0.0.5] - 2026-12-14

### Added

- One-command Proxmox VE installation with optional VLAN, static IPv4, DNS, and resource settings. The container console shows the UniFork address and provides an `update` command.
- First-run setup in the browser for native installations, with a default gateway suggestion, certificate fingerprint detection, and a UniFi API key check before saving.
- Administrators using environment-based configuration can confirm the UniFi controller certificate after signing in. UniFork saves the fingerprint for the configured controller and sends the API key only after authenticating the certificate.

## [0.0.4] - 2026-12-14

### Added

- Release images are also published on Docker Hub as `itwormz/unifork`: the same image index as on GHCR, with the same digest and attestation.

## [0.0.3] - 2026-12-13

### Added

- UniFork follows rule changes made outside it, by hand or from another UniFork: an edited rule is adopted (a draft keeps only its own changes), a deleted rule turns its destination off, and a new rule is imported. Each change is written to the journal once.
- A hand edit of addresses that UniFork tracks from domains or a list waits for your choice: keep the router's addresses as a fixed list, or write the tracked ones back. Until then the router's list stands. The map marks the destination, and the top bar counts open decisions.
- Overlap warnings: when two destinations send the same devices to the same addresses through different exits, the map marks both, the overview shows which rule likely wins, and the plan warns before applying. UniFi does not document which rule wins, so the forecast says "likely". Each new overlap of applied rules is written to the journal once.

### Changed

- English is the default language. The interface opens in Russian only for a Russian browser, and the server writes the journal, logs and messages in English. Older journal entries keep their Russian text.
- The controller settings are renamed: `UNIFORK_URL` is now `UNIFORK_CONTROLLER_URL`, `UNIFORK_TOKEN` is `UNIFORK_CONTROLLER_API_KEY`, and `UNIFORK_CA_FILE` is `UNIFORK_CONTROLLER_CA_FILE`. The old names still work and log a warning.
- The UniFork device in router settings is picked in one field that filters by name, IP or MAC as you type.
- TLS, hashes and randomness use aws-lc-rs instead of ring. TLS connections offer the post-quantum key exchange X25519MLKEM768 first and fall back to X25519.
- Dependencies are updated, among them reqwest 0.13, hickory-resolver 0.26, rusqlite 0.44 (SQLite 3.55) and argon2 0.6. Existing password hashes keep working. Building from source needs Node.js 26.

### Fixed

- On the map, a link's trash icon sits above all the lines and shows for one link at a time. Pointing at it highlights the link it removes, and its tooltip names both ends.
- When the router refuses a discard, the message names the destinations and says what to do: those drafts already run on the router, so applying them only records them in UniFork.
- Checking the IP of one VPN right after another no longer shows the previous VPN's address.
- Long lists in the destination and group overviews show one item per line and fold after five, instead of a cut-off single line.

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
[0.0.3]: https://github.com/itwormz/unifork/releases/tag/v0.0.3
[0.0.4]: https://github.com/itwormz/unifork/releases/tag/v0.0.4
[0.0.5]: https://github.com/itwormz/unifork/releases/tag/v0.0.5
[0.0.6]: https://github.com/itwormz/unifork/releases/tag/v0.0.6
[0.0.7]: https://github.com/itwormz/unifork/releases/tag/v0.0.7
[0.0.8]: https://github.com/itwormz/unifork/releases/tag/v0.0.8
