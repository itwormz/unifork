// The journal in the current language: an event is worded by its kind (and
// variant) from its params. An event the dictionaries do not know, or one
// written before its params were enough, keeps the server's English text.

import { isKey, t } from "../i18n";
import type { CodeView, EventView, Model } from "../server/types";
import { objectTitle } from "./model";
import { reasonText } from "./queue";

export function eventText(e: EventView, m: Model): string {
  const key = `event.${e.kind}${e.params.variant ? `.${e.params.variant}` : ""}`;
  if (!isKey(key)) return e.text;
  const values: Record<string, string> = { ...e.params, name: e.params.name ?? objectTitle(m, e.object) };
  if (e.params.reason !== undefined) values.reason = reasonOf(e);
  if (e.params.fields !== undefined) values.fields = fieldsOf(e.params.fields);
  const missing = [...t(key).matchAll(/\{(\w+)\}/g)].some(([, name]) => !(name in values));
  return missing ? e.text : t(key, values);
}

function reasonOf(e: EventView): string {
  const reason = e.params.reason;
  if (e.kind === "exit_ip_check_failed") {
    const key = `exit.ipError.${reason}`;
    return isKey(key) ? t(key) : reason;
  }
  return reasonText(reason, codesOf(e.params.codes));
}

/** `exit,kill_switch` → the fields in the current language. */
function fieldsOf(codes: string): string {
  return codes
    .split(",")
    .filter(Boolean)
    .map((code) => {
      const key = `drift.field.${code}`;
      return isKey(key) ? t(key) : code;
    })
    .join(", ");
}

function codesOf(json: string | undefined): CodeView[] {
  if (!json) return [];
  try {
    const codes: unknown = JSON.parse(json);
    return Array.isArray(codes) ? (codes as CodeView[]) : [];
  } catch {
    return [];
  }
}
