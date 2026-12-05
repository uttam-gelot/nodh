/**
 * Takes the README and website screenshots, and the video clips, from the demo app
 * (`demo/`).
 *
 *   bun run shots              every screenshot
 *   bun run shots browse       only the screenshots whose name contains "browse"
 *   bun run shots --clip       every video clip
 *
 * It starts the demo server and opens each shot in WebKit (the engine of the macOS app).
 * A screenshot gets a macOS window frame and goes to `docs/screenshots/`. A clip is a
 * WebM recording of the steps and goes to `demo-out/`, for the video project to edit.
 * A shot fails when the page logs a warning or an error, for example a command the demo
 * does not answer.
 */
import { mkdir, writeFile } from "node:fs/promises";
import { fileURLToPath } from "node:url";

import { webkit, type Browser, type Page } from "playwright-core";
import { createServer } from "vite";

type Step =
  | { click: string; role?: "link" | "button" | "tab"; last?: boolean }
  | { type: string; into: string }
  | { wait: number };

type Shot = {
  name: string;
  scenario?: "healthy" | "setup" | "unplugged";
  theme?: "light" | "dark";
  steps?: Step[];
};

/** Video clips. Each records from page load to the end of its steps. */
const CLIPS: Shot[] = [
  {
    name: "run-backup",
    steps: [
      { wait: 1_000 },
      { click: "Flows", role: "link" },
      { click: "Photos to T7" },
      { wait: 800 },
      { click: "Run Backup", role: "button" },
      { wait: 1_000 },
      { click: "Run Backup", role: "button", last: true },
      // The demo backup takes 8 s (`?run-ms=`). Then hold on the result.
      { wait: 11_000 },
    ],
  },
];

const SHOTS: Shot[] = [
  { name: "dashboard-light" },
  { name: "dashboard-dark", theme: "dark" },
  { name: "setup-guide", scenario: "setup" },
  { name: "flow-detail", steps: [{ click: "Flows", role: "link" }, { click: "Photos to T7" }] },
  {
    name: "check-changes",
    steps: [
      { click: "Flows", role: "link" },
      { click: "Photos to T7" },
      { click: "Changes", role: "tab" },
      { click: "Expand all", role: "button" },
    ],
  },
  { name: "browse", steps: [{ click: "Browse", role: "link" }] },
];

/** The app window size in `tauri.conf.json`. */
const WINDOW = { width: 1240, height: 820 };
const SCALE = 2;
/** Space around the window for its shadow. */
const MARGIN = 48;
/** The time every shot shows, so relative times and charts do not change between runs. */
const NOW = new Date("2026-11-28T10:42:00");

const appDir = fileURLToPath(new URL("..", import.meta.url));
const outDir = fileURLToPath(new URL("../../../docs/screenshots/", import.meta.url));
const clipDir = `${appDir}demo-out/`;

async function runStep(page: Page, step: Step): Promise<void> {
  if ("wait" in step) {
    await page.waitForTimeout(step.wait);
    return;
  }
  if ("type" in step) {
    await page.getByPlaceholder(step.into).fill(step.type);
  } else if (step.role) {
    const matches = page.getByRole(step.role, { name: step.click, exact: true });
    await (step.last ? matches.last() : matches.first()).click();
  } else {
    await page.getByText(step.click, { exact: true }).first().click();
  }
  await page.waitForTimeout(500);
}

/** The app, then the same pixels inside a macOS window with traffic lights and a shadow. */
async function frame(
  browser: Browser,
  baseUrl: string,
  png: Buffer,
  dark: boolean,
): Promise<Buffer> {
  const page = await browser.newPage({
    viewport: { width: WINDOW.width + MARGIN * 2, height: WINDOW.height + MARGIN * 2 },
    deviceScaleFactor: SCALE,
  });
  // A fresh page with routed files: WebKit drops large data-URL images.
  const html = `<!doctype html>
    <style>
      html, body { margin: 0; background: transparent; }
      .window { position: absolute; inset: ${MARGIN}px; border-radius: 12px; overflow: hidden;
        box-shadow: 0 0 0 0.5px rgb(0 0 0 / ${dark ? 0.6 : 0.22}), 0 22px 48px rgb(0 0 0 / 0.28); }
      .window img { display: block; width: ${WINDOW.width}px; height: ${WINDOW.height}px; }
      .lights { position: absolute; top: 18px; left: 20px; display: flex; gap: 8px; }
      .lights i { width: 12px; height: 12px; border-radius: 50%;
        box-shadow: inset 0 0 0 0.5px rgb(0 0 0 / 0.15); }
    </style>
    <div class="window"><img src="shot.png">
      <div class="lights"><i style="background:#ff5f57"></i><i style="background:#febc2e"></i><i style="background:#28c840"></i></div>
    </div>`;
  await page.route(`${baseUrl}__frame/**`, (route) =>
    route.request().url().endsWith(".png")
      ? route.fulfill({ body: png, contentType: "image/png" })
      : route.fulfill({ body: html, contentType: "text/html" }),
  );
  try {
    await page.goto(`${baseUrl}__frame/index.html`, { waitUntil: "load" });
    // WebKit paints a large image a moment after it loads.
    await page.locator("img").evaluate((img: HTMLImageElement) => img.decode());
    await page.waitForTimeout(300);
    return await page.screenshot({ omitBackground: true });
  } finally {
    await page.close();
  }
}

async function takeShot(baseUrl: string, shot: Shot, clip: boolean): Promise<void> {
  const browser = await webkit.launch();
  const dark = shot.theme === "dark";
  const context = await browser.newContext({
    viewport: WINDOW,
    deviceScaleFactor: SCALE,
    colorScheme: dark ? "dark" : "light",
    // WebKit records CSS pixels, so a clip is the window size, not the 2x screenshot size.
    recordVideo: clip ? { dir: clipDir, size: WINDOW } : undefined,
  });
  const page = await context.newPage();
  const problems: string[] = [];
  page.on("console", (message) => {
    const text = message.text();
    if (text.includes("React Router Future Flag")) return;
    if (message.type() === "warning" || message.type() === "error") problems.push(text);
  });
  page.on("pageerror", (error) => problems.push(error.message));

  try {
    await page.clock.setFixedTime(NOW);
    await page.addInitScript(`localStorage.setItem("nodh.theme", "${dark ? "dark" : "light"}")`);
    await page.goto(`${baseUrl}?demo=${shot.scenario ?? "healthy"}`, { waitUntil: "networkidle" });
    await page.waitForTimeout(800);
    for (const step of shot.steps ?? []) await runStep(page, step);
    await page.waitForTimeout(400);

    if (problems.length > 0) {
      throw new Error(`${shot.name}: the page logged problems:\n  ${problems.join("\n  ")}`);
    }
    if (clip) {
      await context.close();
      await page.video()?.saveAs(`${clipDir}${shot.name}.webm`);
      await page.video()?.delete();
      process.stdout.write(`saved ${shot.name}.webm\n`);
      return;
    }
    const app = await page.screenshot();
    const framed = await frame(browser, baseUrl, app, dark);
    await writeFile(`${outDir}${shot.name}.png`, framed);
    process.stdout.write(`saved ${shot.name}.png\n`);
  } finally {
    await browser.close();
  }
}

async function main(): Promise<void> {
  const clip = process.argv.includes("--clip");
  const filter = process.argv.slice(2).find((arg) => !arg.startsWith("--"));
  const shots = (clip ? CLIPS : SHOTS).filter((shot) => !filter || shot.name.includes(filter));
  if (shots.length === 0) throw new Error(`no shot matches "${filter}"`);

  await mkdir(clip ? clipDir : outDir, { recursive: true });
  const server = await createServer({
    configFile: `${appDir}vite.demo.config.ts`,
    server: { port: 1421, strictPort: true },
    logLevel: "warn",
  });
  await server.listen();
  try {
    for (const shot of shots) await takeShot("http://127.0.0.1:1421/", shot, clip);
  } finally {
    await server.close();
  }
}

main().catch((error: unknown) => {
  console.error(error);
  process.exitCode = 1;
});
