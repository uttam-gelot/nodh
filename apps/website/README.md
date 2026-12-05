# nodh website

The site is static HTML, CSS and JavaScript in `public/`. It has no build step and no
dependencies. GitHub Pages serves the folder as it is. The domain's DNS is on
Cloudflare, which also adds Search for Agents.

```
public/
  index.html      the page: head, SEO tags, JSON-LD, content
  styles.css      all styles
  main.js         all scripts (the theme script stays inline in the head, so the page does not flash)
  index.md        the page as Markdown, for AI tools (linked from the head)
  llms.txt        a short guide to the site for AI tools
  robots.txt      allows all crawlers, with Cloudflare content signals
  sitemap.xml
  404.html
  site.webmanifest, favicon.ico
  .well-known/security.txt
  img/ fonts/ media/
```

## Run it locally

```bash
python3 -m http.server 8801 --directory apps/website/public
```

Open http://127.0.0.1:8801/. The page follows the system theme. The sun/moon button switches it.

## Change the content

- The FAQ is in three places: the `<details>` list in `index.html`, the `FAQPage` in the
  JSON-LD in the head, and the FAQ section of `index.md`. Change all three.
- When the version changes, update the version in `index.html` (the Download section,
  the footer and `softwareVersion` in the JSON-LD), `index.md` and `llms.txt`.
- When the page changes, set `<lastmod>` in `sitemap.xml` to the date.
- When `styles.css` or `main.js` changes, raise `?v=` on its link in `index.html`. Browsers and
  Cloudflare cache these files, and a new number makes them load the new copy.
- Download links point to `releases/latest/download/<file>`, so a new release needs no
  change here, unless a file name changes in `.github/workflows/release.yml`.

Before you push, run the check. The workflow runs it too.

```bash
node apps/website/check.mjs
```

It checks that the JSON-LD is valid, that the three copies of the FAQ match, that each
local file the page links to exists, and that the SEO files use the site address.

## Deploy

`.github/workflows/website.yml` runs on each push to `main` that changes
`apps/website/`. It runs the check, then publishes `public/` to GitHub Pages. A pull
request runs the check only.

### One-time setup

1. **GitHub Pages.** In the repository, open **Settings › Pages** and set **Source** to
   **GitHub Actions**. Pages on a private repository needs a paid GitHub plan. On a
   public repository it is free.
2. **Domain on Cloudflare.** Buy or move the domain to Cloudflare. In **DNS**, add the
   GitHub Pages records:
   - `A` for `@`: `185.199.108.153`, `185.199.109.153`, `185.199.110.153`, `185.199.111.153`
   - `AAAA` for `@`: `2606:50c0:8000::153`, `2606:50c0:8001::153`, `2606:50c0:8002::153`, `2606:50c0:8003::153`
   - `CNAME` for `www`: `uttam-gelot.github.io`
   Leave the records **DNS only** (grey cloud) for now.
3. **Custom domain on GitHub.** In **Settings › Pages**, enter the domain and save.
   Wait until GitHub shows that the DNS check passed and the certificate is ready
   (minutes to an hour). Then turn on **Enforce HTTPS**. GitHub needs the grey cloud
   for this step, because it checks the DNS records and issues the certificate itself.
   To protect the domain from takeover, also verify it under
   **GitHub › Settings › Pages › Verified domains** (a TXT record).
4. **Turn on the Cloudflare proxy.** Set the records to **Proxied** (orange cloud). In
   **SSL/TLS › Overview**, set the mode to **Full (strict)**. GitHub's certificate is
   valid, so strict works. Do not use **Flexible**: it makes a redirect loop with
   Enforce HTTPS.
5. **Search for Agents.** On the zone's overview page, under **Quick Actions**, turn on
   **Search for Agents**. Cloudflare crawls the site, makes an AI Search index, serves
   `https://<domain>/.well-known/search?q=...`, and adds `agent:` meta tags to each
   page. It is on the Free plan, with limits: 500 pages crawled per day, and 1,000
   semantic and 1,000 full-text queries a month included. Usage past that is billed at
   AI Search prices.
6. **AI crawlers.** In **AI Crawl Control**, make sure AI search and assistant crawlers
   are allowed. Cloudflare can block them by default on a new zone, and a blocked
   crawler cannot read or cite the site. Do not turn on Cloudflare's managed
   `robots.txt`: the site has its own.
7. **Search engines.** Add the site to Google Search Console and Bing Webmaster Tools,
   and submit `https://<domain>/sitemap.xml`. In Cloudflare, turn on **Crawler Hints**
   (Caching › Configuration), which sends IndexNow pings to Bing and others when the
   site changes.

Optional: **Markdown for Agents** converts each page to Markdown for AI tools that ask
for it. It needs the Cloudflare Pro plan. The site already serves `index.md`, so it is
not needed for launch.

### After the first deploy

- Open `https://<domain>/`, `/index.md`, `/llms.txt`, `/robots.txt`, `/sitemap.xml`,
  `/.well-known/security.txt` and a missing page (it shows the 404 page).
- Check `https://<domain>/.well-known/search?q=backup` returns results once Cloudflare
  has crawled the site.
- Run https://isitagentready.com/ on the domain.
- Check the JSON-LD with https://validator.schema.org/ and the share card with a
  link preview tool.

## Change the domain

The address `https://nodh.dev` is in `index.html` (canonical, Open Graph, JSON-LD),
`index.md`, `llms.txt`, `robots.txt`, `sitemap.xml`, `.well-known/security.txt` and
`SITE` in `check.mjs`. Replace it in all of them.
