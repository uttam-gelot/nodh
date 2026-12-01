---
name: "tooling"
description: "Respecting the selected formatter, linter, package manager, and runtime, and keeping code passing them."
metadata:
  generator: payo
  payo-version: "2.4.6"
---

This is a Tauri desktop app (React + TypeScript frontend), not a web app — tooling choices below assume a Bun-run local dev/build loop, not a browser-hosted deploy pipeline.

## Package manager: bun

- Install deps with `bun install`, add with `bun add <pkg>` / `bun add -d <pkg>`. Never use `npm`, `yarn`, or `pnpm` — mixing lockfiles breaks the install.
- Commit `bun.lock` (or `bun.lockb`) with every dependency change. Never `.gitignore` it.
- Run scripts via `bun run <script>` (e.g. `bun run dev`, `bun run build`, `bun run test`), not `npm run`.
- Run one-off TS/JS directly with `bun <file>` — don't reach for `ts-node` or `tsx`.

## Runtime: bun

- Assume Bun APIs are available where they help (e.g. `Bun.env` for config) instead of pulling in Node-only polyfills, but keep Tauri/browser-facing frontend code portable — the renderer still runs in the Tauri webview, so don't use Bun-only globals inside React component code, only in build/dev tooling scripts.
- Target ES2022 per the TS config; don't downlevel-compile for older runtimes.

## Formatter: prettier

- All TypeScript/TSX/JSON/CSS files must be Prettier-clean before commit. Run `bun run format` (or `bunx prettier --write .`) rather than hand-formatting.
- Don't fight Prettier's output with manual line-break/quote edits — if a diff looks odd, run the formatter, don't override it inline.
- Don't add per-file `// prettier-ignore` unless a specific block (e.g. a hand-aligned table) genuinely needs it, and say why in a comment.

## Linter: eslint

- Code must pass `bun run lint` (`bunx eslint .`) with no errors before it's considered done. Treat warnings as things to fix, not ignore.
- Fix root causes over suppressing: don't sprinkle `// eslint-disable-next-line` to silence strict-type or unused-var rules — fix the type or remove the unused code. Only disable a rule inline when the flagged pattern is intentional, and state why on that line.
- Since `strict` TS mode is on, let ESLint's TS-aware rules (`no-unused-vars`, `no-explicit-any`, exhaustive deps for hooks, etc.) drive cleanup — don't cast to `any` to make a lint error disappear.

## Keeping code green

- Before considering any change complete, run format, lint, and the TypeScript compiler (`tsc --noEmit` or equivalent) — all three, not just one.
- Before pushing, run formatter + linter + test suite; only push when all pass (per project git workflow).
- New files must already be Prettier-formatted and ESLint-clean when written — don't write then "fix up" as a separate pass.
- If a shadcn/ui-generated file under `components/ui` trips a lint rule, fix it in place (you own that file post-generation) rather than adding a blanket ignore.
