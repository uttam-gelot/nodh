# Nodh brand assets

Nodh (નોંધ, Gujarati for "note"): a tag holding an "n". The sand stem is the
source; the arch ends in an arrow at the backup.

| File | Use |
|---|---|
| `nodh-logo.svg` | Mark + wordmark, light backgrounds |
| `nodh-logo-on-dark.svg` | Mark + wordmark, dark backgrounds |
| `nodh-mark.svg` | Mark alone, full colour |
| `nodh-mark-cutout.svg` | Mark with the n cut out (transparent), for any background; used in the app |
| `nodh-mark-mono-dark.svg`, `nodh-mark-mono-white.svg` | One colour, n cut out |
| `app-icon.svg`, `app-icon-1024.png` | App icon source (macOS grid): white tile, teal tag |
| `app-icon-dark.svg`, `app-icon-dark-1024.png` | Dark app icon: dark tile, teal `#1E9296` tag. For a future macOS dark icon (needs Icon Composer and Xcode 26) |
| `favicon/` | Website: `favicon.svg`, `favicon.ico`, `apple-touch-icon.png`, `icon-192.png`, `icon-512.png` |

The wordmark is Outfit 500, outlined, so no font is needed.

Colours: teal `#046F73`, sand `#E8B983`, dark `#0C1218`, white `#FFFFFF`.

Regenerate the desktop icons after changing the app icon:

```sh
cd apps/desktop && bun run tauri icon ../../assets/brand/app-icon-1024.png -o src-tauri/icons
```

Then delete the generated `android/` and `ios/` folders.
