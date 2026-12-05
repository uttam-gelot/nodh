// Checks the static site in public/ before it is deployed. No dependencies.
//
// - The JSON-LD in index.html is valid JSON.
// - The FAQ in the page, in the JSON-LD and in index.md has the same questions and answers.
// - Each local file that index.html links to exists.
// - Each absolute URL in the SEO files uses the site address in SITE.
//
// Run: node apps/website/check.mjs

import { existsSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const SITE = "https://nodh.dev";
const dir = join(dirname(fileURLToPath(import.meta.url)), "public");
const read = (name) => readFileSync(join(dir, name), "utf8");
const errors = [];
const fail = (msg) => errors.push(msg);

const decode = (s) =>
  s.replace(/&#x27;|&#39;/g, "'").replace(/&quot;/g, '"').replace(/&lt;/g, "<").replace(/&gt;/g, ">").replace(/&amp;/g, "&");

const html = read("index.html");

// JSON-LD
let graph = [];
const ld = html.match(/<script type="application\/ld\+json">([\s\S]*?)<\/script>/);
if (!ld) fail("index.html has no JSON-LD block");
else {
  try {
    graph = JSON.parse(ld[1])["@graph"] ?? [];
  } catch (e) {
    fail(`JSON-LD is not valid JSON: ${e.message}`);
  }
}

// FAQ: page, JSON-LD and index.md must match.
const page = [...html.matchAll(/<details><summary><h3>(.*?)<\/h3><\/summary><p>(.*?)<\/p><\/details>/g)].map((m) => [
  decode(m[1]),
  decode(m[2]),
]);
const faq = graph.find((n) => n["@type"] === "FAQPage");
const ldFaq = (faq?.mainEntity ?? []).map((q) => [q.name, q.acceptedAnswer?.text]);
const md = read("index.md");
const mdFaq = [...md.split("## FAQ")[1]?.matchAll(/### (.+)\n\n(.+)/g) ?? []].map((m) => [m[1], m[2]]);
if (page.length === 0) fail("index.html has no FAQ items");
for (const [name, other] of [["JSON-LD", ldFaq], ["index.md", mdFaq]]) {
  if (other.length !== page.length) fail(`FAQ: page has ${page.length} items, ${name} has ${other.length}`);
  page.forEach(([q, a], i) => {
    if (!other[i]) return;
    if (other[i][0] !== q) fail(`FAQ ${i + 1}: question differs in ${name}: "${other[i][0]}" vs "${q}"`);
    else if (other[i][1] !== a) fail(`FAQ ${i + 1} ("${q}"): answer differs in ${name}`);
  });
}

// Local files that index.html links to.
const refs = [...html.matchAll(/(?:src|href|poster)="([^"]+)"/g)].map((m) => m[1]);
for (const ref of refs) {
  if (/^(https?:|mailto:|#|\$\{|data:)/.test(ref)) continue;
  const path = ref.split(/[?#]/)[0];
  if (!existsSync(join(dir, path))) fail(`index.html links to a missing file: ${ref}`);
}
const css = read("styles.css");
for (const m of css.matchAll(/url\("?([^")]+)"?\)/g)) {
  if (!m[1].startsWith("data:") && !existsSync(join(dir, m[1]))) fail(`styles.css links to a missing file: ${m[1]}`);
}

// Absolute URLs in the SEO files use SITE.
for (const name of ["index.html", "robots.txt", "sitemap.xml", ".well-known/security.txt"]) {
  const text = read(name);
  for (const m of text.matchAll(/https:\/\/([a-z0-9.-]+)\//g)) {
    const host = m[1];
    if (["github.com", "schema.org", "opensource.org", "www.sitemaps.org"].includes(host)) continue;
    if (`https://${host}` !== SITE) fail(`${name} uses ${host}, not ${SITE}`);
  }
}

if (errors.length) {
  for (const e of errors) console.error(`error: ${e}`);
  process.exit(1);
}
console.log(`website check passed: ${page.length} FAQ items, ${refs.length} links`);
