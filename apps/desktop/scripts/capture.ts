/**
 * Records the demo app frame by frame, for the video project (`apps/video`).
 *
 *   bun run capture              every scene
 *   bun run capture search       only the scenes whose name contains "search"
 *
 * A screen recording drops frames and runs at the speed of the machine. This script
 * stops time instead: the page runs on a fake clock, CSS animations are paused, and
 * between two screenshots the clock and every animation move forward by exactly one
 * frame. The result is smooth at any frame rate, and the same on every run.
 *
 * Each scene goes to `demo-out/<scene>-<theme>/`: numbered PNG frames at 2x, and
 * `scene.json` with the frame rate, the size, and for every step the frame it starts
 * on and the box of the element it acts on. The video project places its cursor and
 * callouts from those boxes, so they stay on the real element.
 */
import { mkdir, rm, writeFile } from "node:fs/promises";
import { fileURLToPath } from "node:url";

import { webkit, type Locator, type Page } from "playwright-core";
import { createServer } from "vite";

type Box = { x: number; y: number; width: number; height: number };

/** Where a step acts. Mirrors the Playwright locators the steps need. */
type Target =
  | { role: "link" | "button" | "tab" | "textbox" | "columnheader"; name: string }
  | { text: string }
  | { placeholder: string }
  /** A CSS selector, for an element with no role or text, such as a scrolling row. */
  | { css: string };

type Step =
  /** Moves the mouse to the target, then clicks it. */
  | { click: Target; label?: string; moveMs?: number }
  /** Moves the mouse onto the target without a click. */
  | { hover: Target; label?: string; moveMs?: number }
  /** Types into the focused field, one key every `keyMs`. */
  | { type: string; keyMs?: number }
  /** Presses one key or chord, such as "Meta+k". */
  | { press: string; label?: string }
  /**
   * Scrolls the target sideways, eased, with the mouse over it: to its start, its end, or
   * until the element `to` names sits in the middle of it.
   */
  | { scroll: Target; to: "start" | "end" | Target; label?: string; ms?: number }
  /** Presses on `drag`, moves to `onto` with the button held, and lets go there. */
  | { drag: Target; onto: Target; label?: string; moveMs?: number }
  /** Names a moment for a callout, with the box of its target. Takes no time. */
  | { mark: string; target: Target }
  /** Lets time run. */
  | { wait: number };

type Scene = {
  name: string;
  scenario?: "healthy" | "setup" | "unplugged";
  /** More demo URL parameters, such as `run-ms=4000` for a shorter backup. */
  query?: string;
  steps: Step[];
};

/** What the video project reads, one per scene. Boxes are in CSS pixels. */
type SceneMeta = {
  name: string;
  theme: "light" | "dark";
  fps: number;
  scale: number;
  width: number;
  height: number;
  frames: number;
  /** The pointer on every frame: x and y in CSS px, and 1 while the button is held. */
  cursor: [number, number, 0 | 1][];
  events: {
    frame: number;
    kind: string;
    label?: string;
    box?: Box;
    /** Where a drag ended. */
    to?: Box;
    mouse?: Point;
  }[];
};

type Point = { x: number; y: number };

const SCENES: Scene[] = [
  {
    name: "home",
    steps: [
      { wait: 1_200 },
      { hover: { text: "Pictures" }, label: "Folders on this Mac", moveMs: 900 },
      { mark: "folder", target: { css: '.desk-card[data-location-id="1"]' } },
      { wait: 1_400 },
      { hover: { text: "Plugged in" }, label: "The drives that hold the copies", moveMs: 900 },
      { mark: "drive", target: { css: '.shelf-card[data-location-id="3"]' } },
      { wait: 1_400 },
      {
        hover: { text: "Away · last here 2 weeks ago" },
        label: "A drive in a drawer",
        moveMs: 800,
      },
      { mark: "away", target: { css: '.shelf-card[data-location-id="7"]' } },
      { wait: 1_400 },
      { hover: { text: "Failed" }, label: "A failed copy shows on its line", moveMs: 800 },
      { mark: "failed", target: { css: ".home-line__flag--error" } },
      { wait: 1_600 },
    ],
  },
  {
    name: "connect",
    steps: [
      { wait: 600 },
      { scroll: { css: ".home-desk__row" }, to: "end", label: "More folders", ms: 1_600 },
      { mark: "desk-end", target: { css: '.desk-card[data-location-id="9"]' } },
      { wait: 900 },
      { scroll: { css: ".home-shelf__row" }, to: "end", label: "More drives", ms: 1_400 },
      { mark: "shelf-end", target: { css: '.shelf-card[data-location-id="12"]' } },
      { wait: 700 },
      {
        scroll: { css: ".home-desk__row" },
        to: { css: '.desk-card[data-location-id="6"]' },
        ms: 1_200,
      },
      { wait: 300 },
      { hover: { css: '.desk-card[data-location-id="6"]' }, label: "No copy yet", moveMs: 700 },
      { mark: "lonely", target: { css: '.desk-card[data-location-id="6"]' } },
      { wait: 700 },
      {
        drag: {
          role: "button",
          name: "Drag onto a drive to back up Projects, or click to choose one",
        },
        onto: { css: '.shelf-card[data-location-id="12"]' },
        label: "Drag to connect",
        moveMs: 1_500,
      },
      { wait: 900 },
      { mark: "create", target: { role: "button", name: "Create Flow" } },
      { wait: 900 },
      { click: { role: "button", name: "Create Flow" }, label: "Create", moveMs: 700 },
      { wait: 1_400 },
      { mark: "connected", target: { css: '.shelf-card[data-location-id="12"]' } },
      { wait: 1_200 },
    ],
  },
  {
    name: "backup",
    query: "run-ms=2500",
    steps: [
      { wait: 600 },
      {
        click: { role: "button", name: "Back up everything plugged in" },
        label: "Back up everything plugged in",
        moveMs: 800,
      },
      { wait: 1_200 },
      { mark: "dialog", target: { css: ".auto-backup-list" } },
      { click: { role: "button", name: "Start Backup" }, label: "Start", moveMs: 700 },
      { wait: 2_000 },
      { mark: "copying", target: { css: ".auto-backup-list" } },
      { wait: 5_000 },
      { mark: "verified", target: { css: ".auto-backup-result" } },
      { wait: 1_500 },
    ],
  },
  {
    name: "search",
    steps: [
      { wait: 600 },
      { press: "Meta+k", label: "⌘K from any screen" },
      { wait: 400 },
      { type: "lisbon" },
      { wait: 500 },
      { mark: "results", target: { placeholder: "Search backed-up files by name or path" } },
      { wait: 1_500 },
      { press: "Enter", label: "Open in Browse" },
      { wait: 1_000 },
      { mark: "state", target: { role: "columnheader", name: "State" } },
      { wait: 500 },
      { click: { text: "DSC_4013.HEIC" }, label: "Tags, notes, and the drive", moveMs: 800 },
      { wait: 400 },
      { mark: "drive", target: { text: "Backup copy" } },
      { wait: 2_100 },
    ],
  },
  {
    name: "tags",
    steps: [
      { wait: 600 },
      { click: { text: "Browse" }, label: "Browse", moveMs: 800 },
      { wait: 700 },
      { click: { text: "List" }, moveMs: 700 },
      { wait: 500 },
      { click: { role: "button", name: "File filters" }, label: "Filters", moveMs: 800 },
      { wait: 500 },
      { click: { role: "textbox", name: "Tag" }, moveMs: 500 },
      { type: "print" },
      { mark: "filter", target: { role: "textbox", name: "Tag" } },
      { wait: 900 },
      { press: "Escape" },
      { wait: 400 },
      { mark: "tagged", target: { text: "Tags" } },
      { wait: 700 },
      { click: { text: "IMG_4102.HEIC" }, label: "Open a tagged file", moveMs: 900 },
      { wait: 700 },
      { click: { role: "textbox", name: "Add tag" }, moveMs: 700 },
      { type: "hallway" },
      { press: "Enter", label: "Add tag" },
      { wait: 600 },
      { mark: "added", target: { role: "button", name: "Remove hallway tag" } },
      { wait: 1_800 },
    ],
  },
];

/** The app window size in `tauri.conf.json`. */
const WINDOW = { width: 1240, height: 820 };
const SCALE = 2;
const FPS = 30;
const FRAME_MS = 1000 / FPS;
/** The time every scene starts at, the same as the screenshots. */
const NOW = new Date("2026-11-28T10:42:00");

const appDir = fileURLToPath(new URL("..", import.meta.url));
const outRoot = `${appDir}demo-out/`;

/**
 * Runs in the page. Pauses every CSS animation and transition and sets each one to the
 * time it would show at `now` on the fake clock. An animation counts from the frame it
 * first appears on, as it would in a live window.
 */
function seekAnimations(now: number): void {
  const w = window as unknown as { __starts?: WeakMap<Animation, number> };
  w.__starts ??= new WeakMap();
  for (const animation of document.getAnimations()) {
    let start = w.__starts.get(animation);
    if (start === undefined) {
      start = now;
      w.__starts.set(animation, start);
      animation.pause();
    }
    animation.currentTime = now - start;
  }
}

class Recorder {
  private frame = 0;
  private mouse: Point = { x: WINDOW.width / 2, y: WINDOW.height / 2 };
  private held = false;
  readonly events: SceneMeta["events"] = [];
  readonly cursor: SceneMeta["cursor"] = [];

  constructor(
    private readonly page: Page,
    private readonly dir: string,
  ) {}

  get frames(): number {
    return this.frame;
  }

  /** One frame: move every clock forward, then save the pixels. */
  async tick(): Promise<void> {
    await this.page.clock.runFor(FRAME_MS);
    const now = this.frame * FRAME_MS;
    await this.page.evaluate(seekAnimations, now);
    const name = String(this.frame).padStart(5, "0");
    await this.page.screenshot({ path: `${this.dir}${name}.png` });
    const round = (v: number) => Math.round(v * 10) / 10;
    this.cursor.push([round(this.mouse.x), round(this.mouse.y), this.held ? 1 : 0]);
    this.frame += 1;
  }

  async hold(ms: number): Promise<void> {
    for (let i = 0; i < Math.round(ms / FRAME_MS); i += 1) await this.tick();
  }

  /** Moves the real mouse in eased steps, one frame each, so hover states play too. */
  async moveTo(to: Point, ms: number): Promise<void> {
    const from = this.mouse;
    const count = Math.max(1, Math.round(ms / FRAME_MS));
    for (let i = 1; i <= count; i += 1) {
      const t = i / count;
      const eased = t < 0.5 ? 4 * t ** 3 : 1 - (-2 * t + 2) ** 3 / 2;
      this.mouse = { x: from.x + (to.x - from.x) * eased, y: from.y + (to.y - from.y) * eased };
      await this.page.mouse.move(this.mouse.x, this.mouse.y);
      await this.tick();
    }
    this.mouse = to;
  }

  /** Presses or releases the mouse button, and keeps the cursor track in step. */
  async button(down: boolean): Promise<void> {
    await (down ? this.page.mouse.down() : this.page.mouse.up());
    this.held = down;
  }

  note(kind: string, extra: Omit<SceneMeta["events"][number], "frame" | "kind"> = {}): void {
    this.events.push({ frame: this.frame, kind, mouse: { ...this.mouse }, ...extra });
  }
}

function locate(page: Page, target: Target): Locator {
  if ("role" in target)
    return page.getByRole(target.role, { name: target.name, exact: true }).first();
  if ("placeholder" in target) return page.getByPlaceholder(target.placeholder).first();
  if ("css" in target) return page.locator(target.css).first();
  return page.getByText(target.text, { exact: true }).first();
}

async function boxOf(locator: Locator): Promise<Box> {
  const box = await locator.boundingBox({ timeout: 3_000 });
  if (!box) throw new Error(`no box for ${locator.toString()}`);
  return box;
}

const centre = (box: Box): Point => ({ x: box.x + box.width / 2, y: box.y + box.height / 2 });

async function runStep(page: Page, rec: Recorder, step: Step): Promise<void> {
  if ("wait" in step) return rec.hold(step.wait);
  if ("mark" in step)
    return rec.note("mark", { label: step.mark, box: await boxOf(locate(page, step.target)) });
  if ("press" in step) {
    rec.note("press", { label: step.label ?? step.press });
    await page.keyboard.press(step.press);
    return rec.tick();
  }
  if ("type" in step) {
    for (const key of step.type) {
      await page.keyboard.type(key);
      await rec.hold(step.keyMs ?? 70);
    }
    return;
  }
  if ("scroll" in step) {
    const locator = locate(page, step.scroll);
    const box = await boxOf(locator);
    await rec.moveTo(centre(box), 500);
    rec.note("scroll", { label: step.label, box });
    const reveal = typeof step.to === "string" ? null : await locate(page, step.to).elementHandle();
    const [from, to] = await locator.evaluate(
      (element, [where, inner]) => {
        const max = element.scrollWidth - element.clientWidth;
        if (!inner) return [element.scrollLeft, where === "end" ? max : 0];
        const row = element.getBoundingClientRect();
        const box = inner.getBoundingClientRect();
        const middle = element.scrollLeft + box.left - row.left + box.width / 2;
        return [element.scrollLeft, Math.min(max, Math.max(0, middle - row.width / 2))];
      },
      [typeof step.to === "string" ? step.to : "element", reveal] as const,
    );
    const count = Math.max(1, Math.round((step.ms ?? 1_200) / FRAME_MS));
    for (let i = 1; i <= count; i += 1) {
      const t = i / count;
      const eased = t < 0.5 ? 4 * t ** 3 : 1 - (-2 * t + 2) ** 3 / 2;
      await locator.evaluate(
        (element, left) => {
          element.scrollLeft = left;
        },
        from + (to - from) * eased,
      );
      await rec.tick();
    }
    return;
  }
  if ("drag" in step) {
    const box = await boxOf(locate(page, step.drag));
    await rec.moveTo(centre(box), 600);
    await rec.button(true);
    await rec.tick();
    const to = await boxOf(locate(page, step.onto));
    rec.note("drag", { label: step.label, box, to });
    await rec.moveTo(centre(to), step.moveMs ?? 1_200);
    await rec.hold(200);
    await rec.button(false);
    return rec.tick();
  }
  const isClick = "click" in step;
  const locator = locate(page, isClick ? step.click : step.hover);
  const box = await boxOf(locator);
  await rec.moveTo(centre(box), step.moveMs ?? 600);
  rec.note(isClick ? "click" : "hover", { label: step.label, box });
  if (isClick) {
    await rec.button(true);
    await rec.tick();
    await rec.button(false);
    await rec.tick();
  }
}

async function captureScene(baseUrl: string, scene: Scene, theme: "light" | "dark"): Promise<void> {
  const dir = `${outRoot}${scene.name}-${theme}/`;
  await rm(dir, { recursive: true, force: true });
  await mkdir(dir, { recursive: true });

  const browser = await webkit.launch();
  try {
    const context = await browser.newContext({
      viewport: WINDOW,
      deviceScaleFactor: SCALE,
      colorScheme: theme,
    });
    const page = await context.newPage();
    const problems: string[] = [];
    page.on("console", (message) => {
      if (message.text().includes("React Router Future Flag")) return;
      if (message.type() === "warning" || message.type() === "error") problems.push(message.text());
    });
    page.on("pageerror", (error) => problems.push(error.message));

    await page.clock.install({ time: NOW });
    await page.addInitScript(`localStorage.setItem("nodh.theme", "${theme}")`);
    const query = scene.query ? `&${scene.query}` : "";
    await page.goto(`${baseUrl}?demo=${scene.scenario ?? "healthy"}${query}`, {
      waitUntil: "networkidle",
    });
    // Let the first data load and the entry animations settle before frame 0.
    await page.clock.runFor(1_500);
    await page.evaluate(() => {
      for (const animation of document.getAnimations()) animation.finish();
    });

    const rec = new Recorder(page, dir);
    const started = performance.now();
    for (const step of scene.steps) await runStep(page, rec, step);
    if (problems.length > 0)
      throw new Error(`${scene.name}: the page logged problems:\n  ${problems.join("\n  ")}`);

    const meta: SceneMeta = {
      name: scene.name,
      theme,
      fps: FPS,
      scale: SCALE,
      width: WINDOW.width,
      height: WINDOW.height,
      frames: rec.frames,
      cursor: rec.cursor,
      events: rec.events,
    };
    await writeFile(`${dir}scene.json`, `${JSON.stringify(meta, null, 2)}\n`);
    const seconds = ((performance.now() - started) / 1000).toFixed(1);
    process.stdout.write(`saved ${scene.name}-${theme}: ${rec.frames} frames in ${seconds} s\n`);
  } finally {
    await browser.close();
  }
}

async function main(): Promise<void> {
  const filter = process.argv.slice(2).find((arg) => !arg.startsWith("--"));
  const only = (["light", "dark"] as const).filter((theme) => process.argv.includes(`--${theme}`));
  const themes = only.length > 0 ? only : (["light", "dark"] as const);
  const scenes = SCENES.filter((scene) => !filter || scene.name.includes(filter));
  if (scenes.length === 0) throw new Error(`no scene matches "${filter}"`);

  const server = await createServer({
    configFile: `${appDir}vite.demo.config.ts`,
    server: { port: 1421, strictPort: true },
    logLevel: "warn",
  });
  await server.listen();
  try {
    for (const scene of scenes) {
      for (const theme of themes) await captureScene("http://127.0.0.1:1421/", scene, theme);
    }
  } finally {
    await server.close();
  }
}

main().catch((error: unknown) => {
  console.error(error);
  process.exitCode = 1;
});
