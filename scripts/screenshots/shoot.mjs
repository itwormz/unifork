import { once } from "node:events";
import { mkdir, readFile, readdir } from "node:fs/promises";
import { createServer } from "node:http";
import { extname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";
import { demoResponses } from "./demo.mjs";

const root = fileURLToPath(new URL("../../", import.meta.url));
const dist = join(root, "ui", "dist");
const output = join(root, "docs", "screenshots");
const brand = join(root, "assets", "brand", "unifork");

const files = new Map([
  ["/ui/", join(dist, "index.html")],
  ["/favicon.ico", join(brand, "favicon.ico")],
]);
for (const name of await readdir(join(dist, "assets"))) {
  files.set(`/ui/assets/${name}`, join(dist, "assets", name));
}
for (const name of await readdir(brand)) {
  files.set(`/assets/brand/unifork/${name}`, join(brand, name));
}

const types = {
  ".html": "text/html",
  ".js": "text/javascript",
  ".css": "text/css",
  ".svg": "image/svg+xml",
  ".ico": "image/x-icon",
  ".png": "image/png",
};
const server = createServer(async (request, response) => {
  const file = files.get(request.url);
  if (!file || request.method !== "GET") {
    response.writeHead(404).end();
    return;
  }
  try {
    const body = await readFile(file);
    response.writeHead(200, {
      "content-type": types[extname(file)] ?? "application/octet-stream",
    }).end(body);
  } catch {
    response.writeHead(500).end();
  }
});

async function shoot(browser, origin, lang, theme, screen, filename) {
  const context = await browser.newContext({
    viewport: { width: 1440, height: 900 },
    deviceScaleFactor: 2,
    timezoneId: "UTC",
    locale: lang === "ru" ? "ru-RU" : "en-US",
    serviceWorkers: "block",
  });
  const errors = [];
  try {
    const responses = demoResponses(lang);
    await context.route("**/*", async (route) => {
      const url = new URL(route.request().url());
      if (url.origin === origin && route.request().method() === "GET") {
        if (Object.hasOwn(responses, url.pathname)) {
          return route.fulfill({ json: responses[url.pathname] });
        }
        if (files.has(url.pathname)) return route.continue();
      }
      errors.push(`Unexpected request: ${route.request().method()} ${url.href}`);
      return route.abort();
    });
    await context.addInitScript(({ lang, theme }) => {
      localStorage.setItem("unifork.lang", JSON.stringify(lang));
      localStorage.setItem("unifork.theme", JSON.stringify(theme));
    }, { lang, theme });

    const page = await context.newPage();
    page.on("pageerror", (error) => errors.push(error.message));
    await page.clock.setFixedTime(new Date("2026-12-12T12:00:00Z"));
    await page.goto(`${origin}/ui/#/${screen}`);
    if (screen === "map") {
      const draft = lang === "ru" ? "Облако Xiaomi" : "Xiaomi Cloud";
      await page.getByText(draft, { exact: true }).waitFor();
      for (const selector of [".link .line[d]", ".shield", ".order-badge"]) {
        await page.locator(`svg.edges ${selector}`).first().waitFor({ state: "attached" });
      }
    } else {
      await page.locator('a[href="#/settings/about"] .badge').waitFor();
      await page.locator('a[download][href^="/api/v2/backups/"]').last().waitFor();
      // Fit the complete Data screen, including the import and export controls.
      await page.addStyleTag({ content: `.screen:has(a[href="#/settings/about"]) { zoom: 0.85; }` });
    }
    await page.evaluate(() => document.fonts.ready);
    await page.screenshot({ path: join(output, filename), animations: "disabled" });
    if (screen === "settings/data") {
      await page.locator('a[href="#/settings/about"]').click();
      await page.getByText("0.0.1", { exact: true }).waitFor();
    }
    console.log(filename);
  } finally {
    await context.close();
    if (errors.length) throw new Error(errors.join("\n"));
  }
}

await mkdir(output, { recursive: true });
server.listen(0, "127.0.0.1");
await once(server, "listening");
const origin = `http://127.0.0.1:${server.address().port}`;
try {
  const browser = await chromium.launch();
  try {
    for (const lang of ["en", "ru"]) {
      const suffix = lang === "ru" ? ".ru.png" : ".png";
      await shoot(browser, origin, lang, "dark", "map", `map-dark${suffix}`);
      await shoot(browser, origin, lang, "light", "map", `map-light${suffix}`);
      await shoot(browser, origin, lang, "light", "settings/data", `settings-data${suffix}`);
    }
  } finally {
    await browser.close();
  }
} finally {
  server.close();
}
