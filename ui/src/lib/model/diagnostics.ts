import { t } from "../i18n";
import type { About } from "../server/types";

export function diagnostics(info: About): string {
  const unknown = t("about.unknown");
  const version = /^\d+\.\d+\.\d+(?:-[\w.-]+)?$/;
  return [
    t("about.diagnosticVersion", { value: version.test(info.version) ? info.version : unknown }),
    t("about.diagnosticBuild", { value: /^[a-f\d]{7,64}$/i.test(info.commit) ? info.commit : unknown }),
    t("about.diagnosticInstall", { value: t(`about.install.${info.install_method}`) ?? unknown }),
    t("about.diagnosticTarget", { value: /^[a-z\d_]+(?:-[a-z\d_]+){2,4}$/i.test(info.target) ? info.target : unknown }),
    t("about.diagnosticRouter", { value: info.router_version && version.test(info.router_version) ? info.router_version : unknown }),
    t("about.diagnosticDatabase", { value: Number.isSafeInteger(info.database_size_bytes) ? info.database_size_bytes! : unknown }),
  ].join("\n");
}
