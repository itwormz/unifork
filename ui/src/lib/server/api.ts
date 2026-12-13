import { t } from "../i18n";
import type {
  About,
  BackupList,
  BackupSettings,
  SettingsImportPreview,
  UpdateStatus,
  ApplyItemView,
  DestinationBody,
  EventView,
  GroupBody,
  Model,
  PlanItemView,
  Preview,
  RefreshSettings,
  RefreshSummary,
  RefreshView,
  RouterCheck,
  RouterInfo,
  RoutingBody,
  VersionDetail,
  ExitIpInfo,
  RouterSettings,
  VersionSummary,
  VpnBody,
} from "./types";

export class ApiError extends Error {
  readonly status: number;
  /** Destinations that still use the entity (409 `in_use`), or that the router already carries (409 `diverged`). */
  readonly destinations?: number[];
  /** Which 409 this is: the entity is used, the router carries drafts, or anything else. */
  readonly reason: "in_use" | "diverged" | "other";
  /** The server's own error text, untranslated; empty when there was none. */
  readonly detail: string;
  /** The server's machine-readable `code`, if it sent one. */
  readonly code: string;
  /** Words the message in the current language. */
  readonly #words: () => string;

  /** `message` as a function is worded again whenever the error is shown. */
  constructor(
    status: number,
    message: string | (() => string),
    destinations?: number[],
    reason: "in_use" | "diverged" | "other" = "other",
    detail = "",
    code = "",
  ) {
    super(typeof message === "string" ? message : message());
    this.#words = typeof message === "string" ? () => message : message;
    this.name = "ApiError";
    this.status = status;
    this.destinations = destinations;
    this.reason = reason;
    this.detail = detail;
    this.code = code;
  }

  /** The message in the current language. */
  get text(): string {
    return this.#words();
  }

  /** The server has no volume to keep edits on. */
  get storageMissing(): boolean {
    return this.status === 503 && this.detail === STORAGE_MISSING;
  }
}

/** What to show where an action failed, in the current language. */
export const errorText = (error: unknown): string => (error instanceof ApiError ? error.text : t("api.failed"));

const STORAGE_MISSING = "storage not configured";

function describe(status: number, text: string, reason: ApiError["reason"], destinations?: number[]): string {
  const list = destinations?.join(", ") ?? "";
  if (status === 409 && reason === "in_use") return t("api.inUse", { list });
  if (status === 409 && reason === "diverged") return t("api.diverged", { list });
  switch (status) {
    case 400:
    case 422:
      return text ? t("api.saveFailedWith", { text }) : t("api.saveFailed");
    case 413:
      return t("backups.tooLarge");
    case 403:
      return t("api.forbidden");
    case 404:
      return t("api.notFound");
    case 409:
      return t("api.conflict");
    case 503:
      // The banner tells the whole story; the panel only says what happened.
      if (text === STORAGE_MISSING) return t("api.notSaved");
      if (text === "router rules not imported yet") return t("api.notImported");
      return t("api.noRouter");
    default:
      return t("api.server", { status });
  }
}

const storageListeners = new Set<() => void>();

/** Calls `listener` whenever a request fails for want of a volume; returns the unsubscribe. */
export function onStorageMissing(listener: () => void): () => void {
  storageListeners.add(listener);
  return () => void storageListeners.delete(listener);
}

async function failure(response: Response): Promise<ApiError> {
  const raw = await response.text().catch(() => "");
  let text = raw;
  let destinations: number[] | undefined;
  let code: unknown;
  try {
    const body = JSON.parse(raw);
    if (body && typeof body === "object") {
      text = typeof body.error === "string" ? body.error : "";
      if (Array.isArray(body.destinations)) destinations = body.destinations;
      code = body.code;
    }
  } catch {
    // plain-text body
  }
  // `code` is the contract; the text match serves servers that predate it.
  const reason: ApiError["reason"] =
    code === "in_use" || code === "diverged"
      ? code
      : destinations && text === "used by destinations"
        ? "in_use"
        : destinations && text === "router differs from applied"
          ? "diverged"
          : "other";
  const status = response.status;
  const wire = typeof code === "string" ? code : "";
  return new ApiError(status, () => describe(status, text, reason, destinations), destinations, reason, text, wire);
}

async function send(method: string, path: string, body?: unknown, headers?: Record<string, string>): Promise<Response> {
  const init: RequestInit = { method, credentials: "same-origin" };
  if (body instanceof Blob) {
    init.headers = { "content-type": "application/octet-stream", ...headers };
    init.body = body;
  } else if (body !== undefined) {
    init.headers = { "content-type": "application/json" };
    init.body = JSON.stringify(body);
  }
  let response: Response;
  try {
    response = await fetch(path, init);
  } catch {
    throw new ApiError(0, () => t("api.noRouter"));
  }
  if (response.status === 401) {
    location.assign("/login");
    throw new ApiError(401, () => t("api.relogin"));
  }
  if (!response.ok) {
    const error = await failure(response);
    if (error.storageMissing) storageListeners.forEach((listener) => listener());
    throw error;
  }
  return response;
}

async function json<T>(method: string, path: string, body?: unknown): Promise<T> {
  return (await send(method, path, body)).json() as Promise<T>;
}

async function empty(method: string, path: string, body?: unknown): Promise<void> {
  await send(method, path, body);
}

/** The logged-in user: only the name. */
export const session = (): Promise<{ user: string }> => json("GET", "/api/v2/session");
export const getModel = (): Promise<Model> => json("GET", "/api/v2/model");

export async function getPlan(): Promise<PlanItemView[]> {
  return (await json<{ items: PlanItemView[] }>("GET", "/api/v2/plan")).items;
}

export async function apply(confirmed: string[]): Promise<ApplyItemView[]> {
  return (await json<{ items: ApplyItemView[] }>("POST", "/api/v2/plan/apply", { confirmed })).items;
}

export const discard = (): Promise<void> => empty("POST", "/api/v2/plan/discard");

async function save(collection: string, id: number | null, body: unknown): Promise<number> {
  const path = `/api/v2/${collection}`;
  const reply =
    id === null
      ? await json<{ id: number }>("POST", path, body)
      : await json<{ id: number }>("PUT", `${path}/${id}`, body);
  return reply.id;
}

export const saveGroup = (id: number | null, body: GroupBody) => save("groups", id, body);
export const saveDestination = (id: number | null, body: DestinationBody) =>
  save("destinations", id, body);
/** Saves the destination's groups, exits and switches as a draft; a refused check answers 422. */
export const saveRouting = (id: number, body: RoutingBody): Promise<void> =>
  empty("PUT", `/api/v2/destinations/${id}/routing`, body);

export const remove = (kind: "groups" | "destinations", id: number): Promise<void> =>
  empty("DELETE", `/api/v2/${kind}/${id}`);

/** Drops one object's draft: an Upsert goes back to the applied value, a Delete is un-marked, a never-applied object disappears. */
export const revertGroup = (id: number): Promise<void> => empty("POST", `/api/v2/groups/${id}/revert`);
export const revertDestination = (id: number): Promise<void> =>
  empty("POST", `/api/v2/destinations/${id}/revert`);

export const setExitEnabled = (id: string, enabled: boolean): Promise<void> =>
  empty("POST", `/api/v2/exits/${encodeURIComponent(id)}/enabled`, { enabled });

export const setExitLabel = (id: string, label: string): Promise<void> =>
  empty("PUT", `/api/v2/exits/${encodeURIComponent(id)}/label`, { label });

/**
 * Keeps the router's hand-edited addresses: the destination becomes a fixed list.
 * `revision` is the rule's look the edit was shown in; a later one answers 409.
 */
export const keepHandEdit = (id: number, revision: string): Promise<void> =>
  empty("POST", `/api/v2/destinations/${id}/hand-edit/keep`, { revision });
/** Writes the tracked addresses over the router's hand edit; 409 as for `keepHandEdit`. */
export const restoreHandEdit = (id: number, revision: string): Promise<void> =>
  empty("POST", `/api/v2/destinations/${id}/hand-edit/restore`, { revision });

export const refreshDestination = (id: number): Promise<RefreshView> =>
  json("POST", `/api/v2/destinations/${id}/refresh`);

/** Stored address versions of a destination, newest first. */
export const destinationVersions = (id: number): Promise<VersionSummary[]> =>
  json("GET", `/api/v2/destinations/${id}/versions`);

/** One version of a destination with its addresses. */
export const destinationVersion = (id: number, vid: number): Promise<VersionDetail> =>
  json("GET", `/api/v2/destinations/${id}/versions/${vid}`);

/** Makes version `vid` Current (a held one confirmed, a previous one rolled back) and syncs the rules. */
export async function acceptVersion(id: number, vid: number): Promise<ApplyItemView[]> {
  return (await json<{ items: ApplyItemView[] }>("POST", `/api/v2/destinations/${id}/versions/${vid}/accept`)).items;
}

/** The journal, newest first, of one object (`destination:5`) or of all. */
export async function events(object?: string, limit?: number): Promise<EventView[]> {
  const query = new URLSearchParams();
  if (object !== undefined) query.set("object", object);
  if (limit !== undefined) query.set("limit", String(limit));
  const text = String(query);
  const q = text ? `?${text}` : "";
  return (await json<{ events: EventView[] }>("GET", `/api/v2/events${q}`)).events;
}

export const routerInfo = (): Promise<RouterInfo> => json("GET", "/api/v2/router");

/** Reads the router (read-only) and counts what it holds; an unreachable router is an answer. */
export const routerCheck = (): Promise<RouterCheck> => json("POST", "/api/v2/router/check");

/** Opens a temporary rule on the router and reads the exit's public address; stored by the server. */
export const checkExitIp = (id: string): Promise<ExitIpInfo> =>
  json("POST", `/api/v2/exits/${encodeURIComponent(id)}/ip-check`);

export const getRouterSettings = (): Promise<RouterSettings> => json("GET", "/api/v2/settings/router");

export const saveRouterSettings = (body: Pick<RouterSettings, "self_device">): Promise<RouterSettings> =>
  json("PUT", "/api/v2/settings/router", body);

export const addressRefreshStatus = (): Promise<RefreshSummary> => json("GET", "/api/v2/settings/refresh/status");

export const refreshAddressesNow = (): Promise<RefreshSummary> => json("POST", "/api/v2/settings/refresh/status");

export const refreshSettings = (): Promise<RefreshSettings> => json("GET", "/api/v2/settings/refresh");

export const saveRefreshSettings = (s: RefreshSettings): Promise<RefreshSettings> =>
  json("PUT", "/api/v2/settings/refresh", s);

/** What a destination would yield now; the server stores nothing. */
export const previewDestination = (body: DestinationBody): Promise<Preview> =>
  json("POST", "/api/v2/destinations/preview", body);

/** Creates a VPN on the router at once (outside the plan). Never log the body: it holds the config and the password. */
export const createVpn = (body: VpnBody): Promise<void> => empty("POST", "/api/v2/exits", body);

/** Deletes a VPN from the router at once; 409 while a destination still lists it among its exits. */
export const deleteVpn = (id: string): Promise<void> => empty("DELETE", `/api/v2/exits/${encodeURIComponent(id)}`);

export const getAbout = () => json<About>("GET", "/api/v2/about");
export const getUpdateStatus = () => json<UpdateStatus>("GET", "/api/v2/about/updates");
export const checkUpdates = () => json<UpdateStatus>("POST", "/api/v2/about/updates/check");
export const setUpdatesEnabled = (enabled: boolean) => json<UpdateStatus>("PUT", "/api/v2/about/updates", { enabled });
export const setAutomaticUpdates = (enabled: boolean) => json<UpdateStatus>("PUT", "/api/v2/about/updates/automatic", { enabled });
export const installUpdate = (version: string) => json<UpdateStatus>("POST", "/api/v2/about/updates/install", { version });


const BACKUPS = "/api/v2/backups";
const BACKUP_SETTINGS = "/api/v2/settings/backups";
export const listBackups = (): Promise<BackupList> => json("GET", BACKUPS);
export const createBackup = (): Promise<void> => empty("POST", BACKUPS);
export const backupUrl = (id: string) => `${BACKUPS}/${encodeURIComponent(id)}`;
export const deleteBackup = (id: string): Promise<void> => empty("DELETE", backupUrl(id));
export const restoreBackup = (id: string): Promise<void> => empty("POST", `${backupUrl(id)}/restore`);
export const uploadBackup = (file: File): Promise<void> => empty("POST", `${BACKUPS}/upload/restore`, file);
export const backupSettings = (): Promise<BackupSettings | null> => json("GET", BACKUP_SETTINGS);
export const saveBackupSettings = (settings: BackupSettings): Promise<BackupSettings> => json("PUT", BACKUP_SETTINGS, settings);

const SETTINGS_TRANSFER = "/api/v2/settings";

export async function exportSettings(): Promise<Blob> {
  return (await send("GET", `${SETTINGS_TRANSFER}/export`)).blob();
}

export const previewSettingsImport = (file: File): Promise<SettingsImportPreview> =>
  json("POST", `${SETTINGS_TRANSFER}/import/preview`, file);

export async function confirmSettingsImport(file: File, preview: SettingsImportPreview): Promise<SettingsImportPreview> {
  const response = await send("POST", `${SETTINGS_TRANSFER}/import/confirm`, file, {
    "x-unifork-import-token": preview.token,
    "x-unifork-replace-drafts": String(preview.replaces_drafts),
  });
  return response.json();
}
