const root = document.documentElement;
const reduce = matchMedia("(prefers-reduced-motion: reduce)").matches;
const $ = (s, el = document) => el.querySelector(s);
const $$ = (s, el = document) => [...el.querySelectorAll(s)];
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const esc = (s) => s.replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);

/* ---------- light and dark mode ---------- */
const modeBtn = $("#mode");
function setMode(mode, save) {
  root.dataset.mode = mode;
  if (save) try { localStorage.setItem("nodh.site.mode", mode); } catch {}
  modeBtn.setAttribute("aria-pressed", String(mode === "dark"));
  $('meta[name="theme-color"]').content = mode === "dark" ? "#05080A" : "#F6F8F8";
}
setMode(root.dataset.mode, false);
modeBtn.addEventListener("click", () => {
  const next = root.dataset.mode === "dark" ? "light" : "dark";
  if (reduce || !document.startViewTransition) return setMode(next, true);
  const r = modeBtn.getBoundingClientRect();
  root.style.setProperty("--vx", `${r.left + r.width / 2}px`);
  root.style.setProperty("--vy", `${r.top + r.height / 2}px`);
  document.startViewTransition(() => setMode(next, true));
});
// Follow a system change, unless the visitor picked a mode on this site.
matchMedia("(prefers-color-scheme: dark)").addEventListener("change", (e) => {
  let saved = null; try { saved = localStorage.getItem("nodh.site.mode"); } catch {}
  if (!saved && !new URLSearchParams(location.search).get("mode")) setMode(e.matches ? "dark" : "light", false);
});

/* ---------- word wrapping for split headings, scroll fill and streamed text ---------- */
function wrapWords(el, make) {
  let i = 0;
  const walk = (node) => [...node.childNodes].forEach((n) => {
    if (n.nodeType === 3) {
      const frag = document.createDocumentFragment();
      n.textContent.split(/(\s+)/).forEach((part) => {
        if (!part) return;
        if (/^\s+$/.test(part)) return frag.append(part);
        frag.append(make(part, i++));
      });
      n.replaceWith(frag);
    } else if (n.nodeType === 1 && n.namespaceURI !== "http://www.w3.org/2000/svg") walk(n);
  });
  walk(el);
  return i;
}
const span = (cls, text, i) => { const s = document.createElement("span"); s.className = cls; s.textContent = text; s.style.setProperty("--i", i); return s; };
if (!reduce) {
  $$("[data-split]").forEach((el) => wrapWords(el, (w, i) => { const o = span("w", "", i); o.append(span("w__i", w, i)); return o; }));
  $$("[data-fill]").forEach((el) => { wrapWords(el, (w, i) => span("f", w, i)); el._w = $$(".f", el); });
  $$(".stagger").forEach((el) => [...el.children].forEach((c, i) => c.style.setProperty("--i", i)));
}

/* ---------- reveal in both directions ---------- */
const hooks = new Map();
const io = new IntersectionObserver((entries) => entries.forEach((e) => {
  const h = hooks.get(e.target);
  if (e.isIntersecting) { e.target.classList.add("is-in"); h?.enter?.(); }
  else if (e.boundingClientRect.top > 0) { e.target.classList.remove("is-in"); h?.leave?.(); }
}), { rootMargin: "0px 0px -12% 0px" });
const watch = (el, enter, leave) => { if (enter || leave) hooks.set(el, { enter, leave }); io.observe(el); };
$$(".reveal, .stagger, [data-split]:not(h1), .compare").forEach((el) => watch(el));

const hero = $(".hero");
const start = () => hero.classList.add("is-in");
Promise.race([document.fonts.ready, sleep(700)]).then(() => requestAnimationFrame(start));

/* ---------- scroll: hero window tilt, text fill, phone nav ---------- */
const nav = $("#nav"), stage = $("#stage"), ribbons = $("#ribbons"), theatre = $("#theatre");
let lastY = scrollY, acc = 0, stopT, ticking = false;
function fill(vh) {
  $$("[data-fill]").forEach((el) => {
    if (!el._w) return;
    const r = el.getBoundingClientRect();
    if (r.bottom < -40 || r.top > vh + 40) return;
    const n = el._w.length;
    const head = ((vh * 0.92 - r.top) / (vh * 0.34)) * (n + 3);
    el._w.forEach((w, i) => {
      const v = Math.min(1, Math.max(0.3, (head - i) / 3)).toFixed(2);
      if (w._v !== v) { w._v = v; w.style.opacity = v; }
    });
  });
}
function chrome(y) {
  if (innerWidth > 760 || y < 90) { root.classList.remove("chrome-hide"); acc = 0; lastY = y; return; }
  const dy = y - lastY; lastY = y;
  acc = dy > 0 ? Math.max(0, acc) + dy : Math.min(0, acc) + dy;
  if (acc > 14) root.classList.add("chrome-hide");
  if (acc < -24) root.classList.remove("chrome-hide");
  clearTimeout(stopT);
  stopT = setTimeout(() => root.classList.remove("chrome-hide"), 450);
}
function frame() {
  ticking = false;
  const y = scrollY, vh = innerHeight;
  nav.classList.toggle("is-scrolled", y > 8);
  if (!reduce) {
    const r = stage.getBoundingClientRect();
    const t = Math.min(1, Math.max(0, (r.top + r.height * 0.5 - vh * 0.25) / (vh * 0.5)));
    stage.style.setProperty("--t", t.toFixed(3));
    ribbons.style.setProperty("--rx", `${(y * 0.22).toFixed(1)}px`);
    const tr = theatre.getBoundingClientRect();
    const k = Math.min(1, Math.max(0, (vh - tr.top) / (vh * 0.75)));
    theatre.style.setProperty("--k", k.toFixed(3));
    fill(vh);
  }
  chrome(y);
}
addEventListener("scroll", () => { if (!ticking) { ticking = true; requestAnimationFrame(frame); } }, { passive: true });
addEventListener("resize", frame);
frame();

/* ---------- card spotlight ---------- */
$$("[data-glow]").forEach((el) => el.addEventListener("pointermove", (e) => {
  const r = el.getBoundingClientRect();
  el.style.setProperty("--mx", `${e.clientX - r.left}px`);
  el.style.setProperty("--my", `${e.clientY - r.top}px`);
}));

/* ---------- ribbon: features, with use cases mixed in ---------- */
const RIBBON = [
  ["Plain files you can open anywhere"], ["Photo shoots", 1], ["Every copy read back and checked"], ["Family photos", 1],
  ["Search with the drive unplugged"], ["Tax papers", 1], ["Resumes after a pulled cable"], ["Video projects", 1],
  ["Tags and notes on any file"], ["Client work", 1], ["MCP server for your AI"], ["Music libraries", 1],
  ["Mac, Windows and Linux"], ["The drive in the drawer", 1], ["Free and open source"],
];
{
  const row = RIBBON.map(([t, u]) => `<span${u ? ' class="u"' : ""}>${esc(t)}<svg><use href="#i-spark"/></svg></span>`).join("");
  $("#ribbon").innerHTML = row + row;
}

/* ---------- hero scene: copy, check, find on a loop ---------- */
const app = $("#app");
const RUN = [
  { n: "IMG_0412.HEIC", s: "4.1 MB", k: "image", h: "b3:9f2c41e0…" },
  { n: "IMG_0413.MOV", s: "182 MB", k: "film", h: "b3:07d1ac5b…" },
  { n: "IMG_0420.HEIC", s: "3.8 MB", k: "image", h: "b3:c4e87a12…" },
  { n: "DSC_4301.HEIC", s: "3.2 MB", k: "image", h: "b3:5a90fe3d…" },
  { n: "DSC_4304.MOV", s: "96 MB", k: "film", h: "b3:e2b6610c…" },
  { n: "Wedding-001.CR3", s: "28 MB", k: "image", h: "b3:81cd0f97…" },
];
const FOUND = [
  { n: "IMG_0412.HEIC", p: "2024/Lisbon/IMG_0412.HEIC", k: "image" },
  { n: "IMG_0413.MOV", p: "2024/Lisbon/IMG_0413.MOV", k: "film" },
  { n: "IMG_0420.HEIC", p: "2024/Lisbon/IMG_0420.HEIC", k: "image" },
  { n: "Lisbon itinerary.pdf", p: "Documents/Travel/Lisbon itinerary.pdf", k: "doc", d: "WD Passport", on: true },
];
const runFiles = $("#run-files"), runBar = $("#run-bar"), runCnt = $("#run-cnt"), runState = $("#run-state");
const t7 = $("#sd-t7"), findQ = $("#find-q"), findRes = $("#find-res"), beats = $$(".beats li");
runFiles.innerHTML = RUN.map((f) => `<li class="file"><span class="file__ic"><svg><use href="#i-${f.k}"/></svg></span><span class="file__n">${f.n}</span><span class="file__s">${f.s}</span><span class="file__x"><i></i><code>${f.h}</code></span><svg class="file__ok"><use href="#i-check"/></svg></li>`).join("");
findRes.innerHTML = FOUND.map((f) => `<li><span class="file__ic"><svg><use href="#i-${f.k}"/></svg></span><span style="min-width:0"><span class="file__n" style="display:block">${f.n}</span><small>${f.p.replace(/Lisbon/g, "<mark>Lisbon</mark>")}</small></span><span class="drive${f.on ? "" : " drive--off"}"><i class="dot${f.on ? "" : " dot--off"}"></i>${f.d || "Samsung T7"}</span></li>`).join("");
const rows = $$(".file", runFiles), hits = $$("li", findRes);
const TOTAL = 1284, fmt = (n) => n.toLocaleString("en-US");
let story = 0;
const beat = (b) => beats.forEach((li) => li.classList.toggle("on", li.dataset.b === b));
function tween(ms, fn, id) {
  return new Promise((res) => {
    const t0 = performance.now();
    const step = (now) => {
      if (id !== story) return res();
      const p = Math.min(1, (now - t0) / ms);
      fn(p);
      p < 1 ? requestAnimationFrame(step) : res();
    };
    requestAnimationFrame(step);
  });
}
function resetScene() {
  app.classList.remove("is-done", "is-pulled", "is-found");
  app.dataset.view = "run";
  rows.forEach((r) => { r.classList.remove("hashing", "hashed"); r.style.setProperty("--p", 0); });
  hits.forEach((h) => h.classList.remove("in"));
  runBar.style.setProperty("--p", 0);
  runCnt.textContent = `0 / ${fmt(TOTAL)}`;
  runState.textContent = "Copying";
  t7.classList.remove("pulled");
  $("small .dot", t7).classList.remove("dot--off");
  $("small span", t7).textContent = "Connected";
  findQ.textContent = "";
}
function endState() {
  resetScene();
  rows.forEach((r) => { r.style.setProperty("--p", 1); r.classList.add("hashed"); });
  runBar.style.setProperty("--p", 1);
  runCnt.textContent = `${fmt(TOTAL)} / ${fmt(TOTAL)}`;
  runState.textContent = "Done";
  app.classList.add("is-done");
  beat("check");
}
async function playStory() {
  const id = ++story;
  const ok = () => id === story;
  const wait = async (ms) => { await sleep(ms); return ok(); };
  while (ok()) {
    resetScene();
    app.classList.remove("is-reset");
    beat("copy");
    // 1. copy: rows fill one after another, the counter climbs
    await tween(3200, (p) => {
      const e = 1 - Math.pow(1 - p, 2);
      runBar.style.setProperty("--p", (e * 0.5).toFixed(3));
      runCnt.textContent = `${fmt(Math.round(TOTAL * e))} / ${fmt(TOTAL)}`;
      rows.forEach((r, i) => r.style.setProperty("--p", Math.min(1, Math.max(0, (p * 3200 - i * 380) / 900)).toFixed(3)));
    }, id);
    if (!(await wait(300))) return;
    // 2. check: each copy is read back and gets its hash
    beat("check");
    runState.textContent = "Reading back every copy";
    for (let i = 0; i < rows.length; i++) {
      rows[i].classList.add("hashing");
      if (!(await wait(330))) return;
      rows[i].classList.remove("hashing"); rows[i].classList.add("hashed");
      const n = Math.round(TOTAL * (i + 1) / rows.length);
      runCnt.textContent = `${fmt(n)} / ${fmt(TOTAL)} checked`;
      runBar.style.setProperty("--p", (0.5 + 0.5 * (i + 1) / rows.length).toFixed(3));
    }
    runState.textContent = "Done";
    app.classList.add("is-done");
    if (!(await wait(1500))) return;
    // 3. unplug the drive, then find the files anyway
    t7.classList.add("pulled");
    $("small .dot", t7).classList.add("dot--off");
    $("small span", t7).textContent = "Unplugged";
    app.classList.add("is-pulled");
    if (!(await wait(1500))) return;
    beat("find");
    app.dataset.view = "find";
    if (!(await wait(500))) return;
    for (const ch of "lisbon") { findQ.textContent += ch; if (!(await wait(110))) return; }
    for (const h of hits) { h.classList.add("in"); if (!(await wait(120))) return; }
    app.classList.add("is-found");
    if (!(await wait(3600))) return;
    app.classList.add("is-reset");
    if (!(await wait(400))) return;
  }
}
if (reduce) endState();
else new IntersectionObserver(([e]) => { if (e.isIntersecting) { if (!app._on) { app._on = true; playStory(); } } else { app._on = false; story++; } }).observe(app);

/* ---------- search demo (example catalog, made-up files) ---------- */
const FILES = [
  { n: "IMG_0412.HEIC", p: "2024/Lisbon/IMG_0412.HEIC", k: "image", tag: "print", d: "Samsung T7", on: false },
  { n: "IMG_0413.MOV", p: "2024/Lisbon/IMG_0413.MOV", k: "film", d: "Samsung T7", on: false },
  { n: "IMG_0420.HEIC", p: "2024/Lisbon/IMG_0420.HEIC", k: "image", note: "first night", d: "Samsung T7", on: false },
  { n: "Lisbon itinerary.pdf", p: "Documents/Travel/Lisbon itinerary.pdf", k: "doc", d: "WD Passport", on: true },
  { n: "IMG_0431.MOV", p: "2024/Lisbon/IMG_0431.MOV", k: "film", d: "WD Passport", on: true },
  { n: "DSC_4310.DNG", p: "2025/Family/DSC_4310.DNG", k: "image", tag: "print", d: "Samsung T7", on: false },
  { n: "Wedding-001.CR3", p: "2023/Wedding/Wedding-001.CR3", k: "image", tag: "print", d: "Archive HDD", on: false },
  { n: "Tax return 2025.pdf", p: "Documents/Tax/Tax return 2025.pdf", k: "doc", d: "WD Passport", on: true },
  { n: "Tax receipts.zip", p: "Documents/Tax/Tax receipts.zip", k: "doc", d: "Archive HDD", on: false },
  { n: "DSC_4304.MOV", p: "2025/Family/DSC_4304.MOV", k: "film", d: "Samsung T7", on: false },
  { n: "Set-02.flac", p: "Music/Live/Set-02.flac", k: "doc", note: "best encore", d: "WD Passport", on: true },
  { n: "Wedding-speech.MOV", p: "2023/Wedding/Wedding-speech.MOV", k: "film", tag: "print", d: "Archive HDD", on: false },
];
const q = $("#q"), list = $("#results"), count = $("#count");
const chips = $$(".chip"), drives = $$(".drv");
let drive = "", shown = new Set(), touched = false;
const hl = (text, term) => {
  if (!term || term.startsWith("#")) return esc(text);
  const at = text.toLowerCase().indexOf(term);
  return at < 0 ? esc(text) : esc(text.slice(0, at)) + `<mark>${esc(text.slice(at, at + term.length))}</mark>` + esc(text.slice(at + term.length));
};
const match = (f, term) => !term || (term.startsWith("#") ? f.tag === term.slice(1) : (f.p + " " + (f.note || "") + " " + (f.tag || "")).toLowerCase().includes(term));
function render() {
  const term = q.value.trim().toLowerCase();
  const byTerm = FILES.filter((f) => match(f, term));
  const hits = byTerm.filter((f) => !drive || f.d === drive);
  chips.forEach((c) => c.setAttribute("aria-pressed", String(c.dataset.q === q.value.trim())));
  $$("[data-n]").forEach((el) => (el.textContent = byTerm.filter((f) => !el.dataset.n || f.d === el.dataset.n).length));
  const nd = new Set(hits.map((h) => h.d)).size;
  count.textContent = `${hits.length} ${hits.length === 1 ? "result" : "results"} on ${nd} ${nd === 1 ? "drive" : "drives"}`;
  const next = new Set(hits.map((f) => f.p));
  let i = 0;
  list.innerHTML = hits.length ? hits.map((f) => `
    <li class="result${shown.has(f.p) || reduce ? "" : " is-new"}" style="--i:${shown.has(f.p) ? 0 : i++}">
      <span class="result__icon"><svg aria-hidden="true"><use href="#i-${f.k}"/></svg></span>
      <span style="min-width:0">
        <span class="result__name">${hl(f.n, term)}</span>
        <span class="result__path">${hl(f.p, term)}${f.tag ? ` <span class="result__tag">#${f.tag}</span>` : ""}${f.note ? ` <span class="result__tag">“${hl(f.note, term)}”</span>` : ""}</span>
      </span>
      <span class="drive${f.on ? "" : " drive--off"}"><i class="dot${f.on ? "" : " dot--off"}"></i>${f.d} · ${f.on ? "connected" : "unplugged"}</span>
    </li>`).join("") : `<li class="results__empty">No files match “${esc(q.value)}”${drive ? ` on ${esc(drive)}` : ""}.</li>`;
  shown = next;
}
q.addEventListener("input", () => { touched = true; render(); });
q.addEventListener("focus", () => (touched = true));
chips.forEach((c) => c.addEventListener("click", () => { touched = true; q.value = c.dataset.q; render(); }));
drives.forEach((b) => b.addEventListener("click", () => {
  touched = true; drive = b.dataset.drive;
  drives.forEach((d) => d.setAttribute("aria-pressed", String(d === b)));
  render();
}));
const isMac = /Mac|iPhone|iPad/.test(navigator.platform);
if (!isMac) $("#kbd").textContent = "Ctrl K";
addEventListener("keydown", (e) => {
  if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") {
    e.preventDefault();
    q.scrollIntoView({ block: "center", behavior: reduce ? "auto" : "smooth" });
    q.focus({ preventScroll: true }); q.select();
  }
});
if (reduce) render();
else {
  q.value = ""; render();
  let typed = false;
  watch($(".finder"), async () => {
    if (typed || touched) return;
    typed = true;
    await sleep(500);
    for (const ch of "lisbon") { if (touched) return; q.value += ch; render(); await sleep(120); }
  });
}

/* ---------- plain files: lines appear, hashes scramble ---------- */
$$(".tree").forEach((pre) => {
  pre.innerHTML = pre.innerHTML.split("\n").map((l, i) => `<span class="ln" style="--i:${i}">${l || " "}</span>`).join("");
});
const hashes = $$(".tree .h").map((el) => ({ el, text: el.textContent }));
function scramble() {
  if (reduce) return;
  const hex = "0123456789abcdef";
  let n = 0;
  const id = setInterval(() => {
    hashes.forEach(({ el, text }) => (el.textContent = n > 14 ? text : text.replace(/[0-9a-f]/g, () => hex[(Math.random() * 16) | 0])));
    if (++n > 15) clearInterval(id);
  }, 55);
}
watch($("#compare"), scramble);
$(".pane").addEventListener("pointerenter", scramble);

/* ---------- check counter ---------- */
const verify = $("#verify");
const vnum = $("[data-count]", verify);
function runVerify() {
  if (reduce) { verify.classList.add("done"); verify.style.setProperty("--p", 1); return; }
  const total = +vnum.dataset.count, t0 = performance.now(), dur = 2400;
  verify.classList.remove("done");
  cancelAnimationFrame(verify._raf);
  const step = (now) => {
    const p = Math.min(1, (now - t0) / dur), e = 1 - Math.pow(1 - p, 3);
    vnum.textContent = Math.round(total * e).toLocaleString("en-US");
    verify.style.setProperty("--p", e.toFixed(3));
    if (p < 1) verify._raf = requestAnimationFrame(step); else verify.classList.add("done");
  };
  verify._raf = requestAnimationFrame(step);
}
watch($(".shotwrap"), runVerify);

/* ---------- MCP chat: plays like a live conversation ---------- */
const steps = $$("#chat [data-step]");
const stream = $("#chat .stream");
if (!reduce) wrapWords(stream, (w, i) => span("s", w, i));
let run = 0;
async function playChat() {
  const id = ++run;
  steps.forEach((s) => s.classList.remove("on"));
  if (reduce) { steps.filter((s) => !s.classList.contains("typing")).forEach((s) => s.classList.add("on")); return; }
  const at = [0, 900, 1500, 2100];
  for (let i = 0; i < 4; i++) { await sleep(i ? at[i] - at[i - 1] : 200); if (id !== run) return; steps[i].classList.add("on"); }
  await sleep(1200); if (id !== run) return;
  steps[3].classList.remove("on"); steps[4].classList.add("on");
}
watch($("#chat"), playChat, () => { run++; steps.forEach((s) => s.classList.remove("on")); });
$("#replay").addEventListener("click", playChat);
if (reduce) playChat();

/* ---------- tabs with a sliding indicator ---------- */
function tabset(list, onSelect) {
  const tabs = $$("[role=tab]", list), ind = $(".tabs__ind", list);
  const select = (name, focus) => tabs.forEach((t) => {
    const on = t.dataset.tab === name;
    t.setAttribute("aria-selected", String(on));
    t.tabIndex = on ? 0 : -1;
    document.getElementById(t.getAttribute("aria-controls")).hidden = !on;
    if (on) {
      ind.style.width = `${t.offsetWidth}px`;
      ind.style.height = `${t.offsetHeight}px`;
      ind.style.transform = `translate(${t.offsetLeft}px, ${t.offsetTop}px)`;
      if (focus) t.focus();
    }
  });
  tabs.forEach((t, i) => {
    t.addEventListener("click", () => select(t.dataset.tab));
    t.addEventListener("keydown", (e) => {
      const d = e.key === "ArrowRight" ? 1 : e.key === "ArrowLeft" ? -1 : 0;
      if (d) select(tabs[(i + d + tabs.length) % tabs.length].dataset.tab, true);
    });
  });
  addEventListener("resize", () => { const t = tabs.find((x) => x.tabIndex === 0); if (t) select(t.dataset.tab); });
  return select;
}
const ua = navigator.userAgent;
const os = /Windows/.test(ua) ? "win" : /Linux|X11/.test(ua) && !/Android/.test(ua) ? "linux" : "mac";
$$("[data-download-label]").forEach((el) => (el.textContent = `Download for ${{ mac: "Mac", win: "Windows", linux: "Linux" }[os]}`));
const tabsets = $$(".tabs").map((list) => { const sel = tabset(list); return () => sel($("[aria-selected=true]", list).dataset.tab); });
tabsets.forEach((f) => f());
document.fonts.ready.then(() => tabsets.forEach((f) => f()));

/* ---------- download: one picker, set to the visitor's system ---------- */
const REL = "https://github.com/uttam-gelot/nodh/releases/latest";
const GET = {
  mac: { name: "Mac", label: "macOS", file: "Nodh-universal.dmg", what: "Apple silicon and Intel", href: `${REL}/download/Nodh-universal.dmg`,
    note: "Not signed yet. On first open, go to System Settings › Privacy &amp; Security and click Open Anyway.",
    sh: `curl -fsSL ${REL}/download/install.sh | sh`, shNote: "Puts <code>nodh</code> in <code>~/.local/bin</code>, never uses sudo, and checks the download against the release checksums." },
  win: { name: "Windows", label: "Windows", file: "Nodh-windows-x86_64-setup.exe", what: "64-bit installer", href: `${REL}/download/Nodh-windows-x86_64-setup.exe`,
    note: "Not signed yet. If SmartScreen stops it, click More info, then Run anyway.",
    sh: `irm ${REL}/download/install.ps1 | iex`, ps: true, shNote: "Run in PowerShell. Puts <code>nodh.exe</code> in <code>%LOCALAPPDATA%\Programs\nodh\bin</code> and adds it to your PATH." },
  linux: { name: "Linux", label: "Linux", file: "Nodh-linux-x86_64.AppImage", what: "x86_64", href: `${REL}/download/Nodh-linux-x86_64.AppImage`,
    note: `Also a <code>.deb</code> and ARM64 builds on the <a href="${REL}">latest release</a>.`,
    sh: `curl -fsSL ${REL}/download/install.sh | sh`, shNote: "Puts <code>nodh</code> in <code>~/.local/bin</code>, never uses sudo, and checks the download against the release checksums." },
};
const pick = $("#pick"), pickBtn = $("#pick-btn"), pickList = $("#pick-list"), opts = $$("[role=option]", pickList);
let act = 0;
function setOs(k) {
  const g = GET[k];
  opts.forEach((o) => o.setAttribute("aria-selected", String(o.dataset.os === k)));
  $("#pick-ic").setAttribute("href", `#os-${k}`);
  pickBtn.setAttribute("aria-label", `Choose your system. Now: ${g.label}`);
  $("#get-btn").href = g.href;
  $("#get-label").textContent = `Download for ${g.name}`;
  $("#get-meta").innerHTML = `<b>${g.file}</b> · ${g.what}`;
  $("#get-note").innerHTML = g.note;
  $("#sh-code").textContent = g.sh;
  $("#sh-note").innerHTML = g.shNote;
  $$("#sh-box, [data-shell]").forEach((b) => { b.classList.toggle("cmd--ps", !!g.ps); b.classList.toggle("cmd--sh", !g.ps); });
}
setOs(os);
// Our own dropdown: a button and a listbox, with arrow keys, Enter, Escape and click-outside.
const mark = (i) => { act = (i + opts.length) % opts.length; opts.forEach((o, j) => o.classList.toggle("is-active", j === act)); pickList.setAttribute("aria-activedescendant", opts[act].id); };
function openPick(open) {
  pick.classList.toggle("is-open", open);
  pickBtn.setAttribute("aria-expanded", String(open));
  if (open) { mark(opts.findIndex((o) => o.getAttribute("aria-selected") === "true")); pickList.focus({ preventScroll: true }); }
}
const choose = (i) => { setOs(opts[i].dataset.os); openPick(false); pickBtn.focus(); };
pickBtn.addEventListener("click", () => openPick(!pick.classList.contains("is-open")));
pickBtn.addEventListener("keydown", (e) => { if (e.key === "ArrowDown" || e.key === "ArrowUp") { e.preventDefault(); openPick(true); } });
pickList.addEventListener("keydown", (e) => {
  if (e.key === "ArrowDown") { e.preventDefault(); mark(act + 1); }
  else if (e.key === "ArrowUp") { e.preventDefault(); mark(act - 1); }
  else if (e.key === "Enter" || e.key === " ") { e.preventDefault(); choose(act); }
  else if (e.key === "Escape" || e.key === "Tab") { openPick(false); if (e.key === "Escape") pickBtn.focus(); }
});
opts.forEach((o, i) => { o.addEventListener("click", () => choose(i)); o.addEventListener("pointermove", () => act !== i && mark(i)); });
document.addEventListener("pointerdown", (e) => { if (!pick.contains(e.target)) openPick(false); });
requestAnimationFrame(() => $$(".tabs").forEach((t) => t.classList.add("ready")));
$$("[data-tab-link]").forEach((a) => (a.href = "#cli"));

/* ---------- tour film with chapters ---------- */
const tour = $("#tour-film"), chapters = $$("#chapters button");
function playTour(t) {
  theatre.classList.add("is-playing");
  tour.controls = true;
  if (t !== undefined) { if (tour.readyState < 1) tour.addEventListener("loadedmetadata", () => (tour.currentTime = t), { once: true }); else tour.currentTime = t; }
  tour.play().catch(() => {});
}
$("#tour-play").addEventListener("click", () => playTour());
chapters.forEach((b) => b.addEventListener("click", () => playTour(+b.dataset.t)));
tour.addEventListener("timeupdate", () => chapters.forEach((b) => {
  const a = +b.dataset.t, z = +b.dataset.end, t = tour.currentTime;
  b.classList.toggle("is-on", t >= a && t < z);
  b.style.setProperty("--p", Math.min(1, Math.max(0, (t - a) / (z - a))).toFixed(3));
}));
tour.addEventListener("ended", () => { theatre.classList.remove("is-playing"); tour.controls = false; });

/* ---------- copy buttons ---------- */
$$("[data-copy]").forEach((b) => b.addEventListener("click", async () => {
  const label = $("span", b);
  try { await navigator.clipboard.writeText(b.previousElementSibling.textContent); label.textContent = "Copied"; b.classList.add("is-done"); }
  catch { label.textContent = "Select and copy"; }
  setTimeout(() => { label.textContent = "Copy"; b.classList.remove("is-done"); }, 1800);
}));
