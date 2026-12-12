# Portable settings

In **Settings → Data**, export downloads the applied configuration. The JSON file carries `format: "unifork-settings"`, `version: 1`, the application version and the export time in Unix seconds. Its sections are:

| Field | Contents |
| --- | --- |
| `groups` | Group IDs, names and selections of networks and devices |
| `destinations` | Editable destinations, including ordered exit IDs, groups, domain and list sources, per-destination DNS and saved address entries with their origins |
| `networks`, `exits` | Reference names and exit kinds used for matching, with any applied exit labels |
| `refresh` | Global DNS resolvers and address refresh settings |

Credentials, VPN profiles, router connection settings and refresh history stay on the original instance. List URLs are limited to HTTPS without credentials, queries or fragments. The importer accepts files up to 8 MiB.

## Import and matching

Import replaces the editable configuration. Applied groups and destinations with the same file ID are updated in place. New ones receive local IDs, and missing ones become deletion drafts. Router-owned destinations are kept, along with any groups they still require. A draft can be discarded in the usual way before applying.

- Exits match by ID with a compatible kind, then by a unique exact name and kind. The matched exits keep the file's order.
- Local networks match by ID and exact name, then by a unique exact name.
- Devices match by normalized MAC. Known offline devices are eligible.
- Preview lists missing or ambiguous matches. It keeps matching members of a group and skips a group with none. If the skipped group already exists locally, its applied copy stays. Destinations keep matching links, and may be imported without active routing when their links cannot be rebuilt.

Existing drafts are replaced only after explicit confirmation. Review the proposed additions, changes, deletions, unresolved references and warnings. Confirming creates drafts without writing to the router. Open the map and use **Apply** to review and run the normal plan.

## API

All three endpoints require an authenticated session.

| Endpoint | Request and response |
| --- | --- |
| `GET /api/v2/settings/export` | JSON attachment with the applied settings |
| `POST /api/v2/settings/import/preview` | Raw file bytes. Returns `token`, `replaces_drafts`, `changes`, `unresolved` and `warnings` |
| `POST /api/v2/settings/import/confirm` | Same raw bytes with `X-UniFork-Import-Token` from the preview. If `replaces_drafts` is true, send `X-UniFork-Replace-Drafts: true`. Returns the confirmed change summary |

The token binds the original bytes and the proposed result to the state observed at preview time. If the proposed changes or relevant state change, request a fresh preview.
