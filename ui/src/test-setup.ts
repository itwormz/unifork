// Tests read the Russian texts: every test starts in Russian.

import { beforeEach } from "vitest";
import { lang } from "./lib/i18n";

beforeEach(() => lang.set("ru"));
