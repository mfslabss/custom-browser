# Plugins and the marketplace: design

This is the plan for plugins and the plugin marketplace. It follows the project plan
("Core ships traits only. User installs what they need." and "Marketplace: files, not
code") and the rule that the browser stays as light as possible.

Short version: start with plugins that are **just data files** (a theme, a search engine),
installed by a small command or the Plugins panel, with **no plugin code running inside
the browser**. A catalog lists the packs (section 6). Leave real code plugins (WASM) for
much later. Section 7 says what each plugin you want in the catalog would take.

## 1. What a plugin is

A plugin is something you add to the browser to change how it looks or behaves, without
changing the browser's own code. There are two very different kinds:

| Kind | What it is | Examples | Risk | Weight |
| --- | --- | --- | --- | --- |
| **Pack** (data) | A file the browser reads, like a settings file | Themes, search engines, filter lists, backgrounds, sounds, icons, gesture maps | Low: a file cannot do anything by itself | Almost none |
| **Mod** (code) | A small program the browser runs | Ad blocker logic, a VPN router, a page dark-mode script | High: code can do harm or slow things down | Needs a sandbox, which costs memory |

The plan's marketplace is "files, not code", so the marketplace starts with **packs only**.
Code mods come last, and only in a sandbox.

### How packs connect to the browser: "hooks"

The plan lists hook traits such as `ThemeProvider`, `NetworkFilter` and `AudioPolicy`.
A hook is a spot in the browser's own code that asks "is there a plugin for this?". For
packs, the hook is simply a file the browser already reads:

| Hook in the plan | Pack that feeds it | Status |
| --- | --- | --- |
| `ThemeProvider` | `theme` pack: a set of design tokens | **Stage 1** |
| (search layer) | `search` pack: a search engine address | **Stage 1** |
| Export button | `notes` pack: the list of note apps to export to (see [note-export.md](note-export.md)) | **Built** |
| `NetworkFilter` | filter list (EasyList format), run by adblock-rust | Stage 4 |
| `ContentMutator` | declarative mod (.yml), e.g. "make this site dark" | Stage 4 |
| `ProxyRouter` | WireGuard `.conf` file | Stage 4 |
| `AudioPolicy`, `UsagePolicy`, `HardwareBudget` | small settings files | Stage 4 |
| app background | `backdrop` pack: where the background picture comes from (your Wallpaper Engine or Lively wallpaper, or a picture file) | **Built** |
| sounds, icons | media files (.svg, .ogg) | Stage 4 |

Each hook is written once, in the browser, by us. A pack only supplies data for it. That
keeps the browser fast and safe: no plugin can do anything a hook does not allow.

## 2. How a pack is packaged and loaded

**Stage 1 format: one JSON file per pack**, named `<something>.plugin.json`:

```json
{
  "id": "midnight",
  "name": "Midnight",
  "version": "1.0.0",
  "author": "mason",
  "description": "A near-black theme with a purple accent.",
  "kind": "theme",
  "theme": { "color": { "accent": "#a78bfa" } }
}
```

```json
{
  "id": "brave-search",
  "name": "Brave Search",
  "version": "1.0.0",
  "kind": "search",
  "search": { "name": "Brave Search", "url": "https://search.brave.com/search?q={query}" }
}
```

- `id`: short name, lowercase letters, digits and `-` only. It is also the file name once
  installed, so it cannot point anywhere else on disk.
- `kind`: which hook it feeds. Unknown kinds are refused, so an old browser never
  half-installs a pack it does not understand.
- The `theme` part is exactly the format of `theme/tokens.json` and is checked by the same
  code, so a broken theme is refused at install time.

Later, packs that need several files (a background shader plus a preview image) become a
`.zip` with the same `plugin.json` inside. That is not needed yet.

**Where they live.** Installed packs are kept in the `plugins/` folder (or the folder in
the `CUSTOM_BROWSER_PLUGINS` environment variable). That folder is your data, so Git
ignores it.

**How "using" a pack works in stage 1.** Choosing a pack copies its data into the file the
browser already reads: a theme into `theme/tokens.json`, a search engine into
`settings/search.json`. The first time, the file it replaces is kept as
`tokens.backup.json` (or `search.backup.json`) next to it, so your own look is never lost.
Theme changes show up instantly thanks to the live reload you already have; a new search
engine is used the next time the browser starts. This means the
browser itself does not even know plugins exist yet, so they cost nothing at runtime.

## 3. Safety and permissions

- **Packs never run code.** They are parsed as strict JSON: unknown fields are errors, a
  file over 1 MB is refused, and every value is checked (colours, sizes, addresses).
- **Downloads use `https://` only**, have a time limit, and are checked before anything is
  written. In stage 2 the catalog also lists each file's SHA-256 fingerprint, and the
  download must match it, so a file cannot be swapped on the server.
- **Search packs** must use an `http(s)` address with `{query}` in it.
- **Permissions (for later code mods).** A mod's `plugin.json` will list what it needs,
  such as `"permissions": ["network", "page-content"]`. The browser shows that list
  before installing and the sandbox blocks everything not on it. A mod with no
  permissions can only compute, not read pages or touch files.
- **Sandbox (for later code mods).** Mods would be WebAssembly (WASM) modules run by a
  small interpreter such as `wasmi`. WASM code can only call functions the browser hands
  it, so it cannot open files or the network by itself. This is what the plan calls
  "WASM mods (Phase 4+)".

## 4. What the marketplace is

The marketplace is just **a list of packs** plus a way to install and update them:

1. **Catalog:** one file, `catalog.json`, listing every pack: id, name, kind, version, a
   short description, the download address and the SHA-256 fingerprint.
2. **Install:** the browser reads the catalog, downloads the chosen pack, checks the
   fingerprint, and saves it in `plugins/`.
3. **Update:** compare the installed version with the catalog's; download newer ones.
4. **Submitting a pack:** someone opens a pull request on the catalog repository. You
   review it and press Merge. That review is the marketplace's safety check.

### Hosting: free

Put the catalog and the pack files in **a public GitHub repository** (for example
`mfslabss/custom-browser-plugins`). The browser downloads them from
`raw.githubusercontent.com`, which is free, fast and needs no server. If it ever grows,
the same files can move to GitHub Pages or Cloudflare R2 (also free at small scale)
without changing the format. There is no server code to run or pay for.

## 5. Staged plan

| Stage | What | Size | Status |
| --- | --- | --- | --- |
| **1** | Theme and search packs as JSON, `plugins/` folder, `plugin` command: list, install from a file or `https://` address, use, remove | Small, no new crates | **Built** (PR 6) |
| **2** | Catalog: `catalog/catalog.json` with a SHA-256 fingerprint per pack, `plugin search`, `plugin install <id>`, `plugin update` | Small, no new crates | **Built** |
| **3** | A **Plugins** panel inside the browser to browse, install, switch, update and remove packs with clicks | Small | **Built** (first version) |
| 4 | More pack kinds, each with its hook in the browser: backdrops (**built**), filter lists, sounds, icons, declarative mods (.yml), WireGuard `.conf`; `.zip` packs | Medium per kind | Backdrops built; the rest designed, see section 7 |
| 5 | Code mods in a WASM sandbox with a permission list; signed catalog entries | Large | Only if packs are not enough |

## 6. Using the catalog and the Plugins panel

**In the browser:** click **Plugins** in the toolbar (or press Ctrl+Shift+P). A panel opens
on the right with every pack in the catalog. Click **Install**, then **Use**. A theme
changes at once; a search engine is used from your next search. **Update to …** shows up
when the catalog has a newer version, and **Remove** deletes a pack (the look and search
engine it set stay until you pick another). The bottom of the panel lists the plugins
that are planned but not built yet.

**Looks to start from.** The browser comes with a plain, clean dark look. The catalog
has **Graphite** (that same plain look, to get back to the default), **Porcelain** (a
clean light look), **Polished** (the fancier look: rounder corners, soft shadows, a
gradient background and curved tabs), and Midnight and Daylight.

**From the command line** (PowerShell or Command Prompt, in the `custom-browser` folder):

```
cargo run -- plugin search
cargo run -- plugin install midnight
cargo run -- plugin use midnight
cargo run -- plugin update
cargo run -- plugin list
```

`plugin install` still takes a file or an `https://` address of a `.plugin.json` file
too. To go back to the look you had before your first pack, copy
`theme/tokens.backup.json` over `theme/tokens.json`.

**Where the catalog is.** For now it is the [`catalog/`](../catalog/) folder in this
repository: `catalog.json` plus the pack files in `catalog/packs/`. Which catalog the
browser reads is set in [`settings/plugins.json`](../settings/plugins.json). Pack
addresses inside the catalog are relative to it, so to read the catalog straight from
GitHub instead, change that file to:

```json
{
  "catalog": "https://raw.githubusercontent.com/mfslabss/custom-browser/main/catalog/catalog.json"
}
```

(this needs the repository to be public, or the catalog moved to its own public
repository such as `mfslabss/custom-browser-plugins`). The `CUSTOM_BROWSER_CATALOG`
environment variable overrides the setting for a single run.

**Adding a pack to the catalog.** Put the `.plugin.json` file in `catalog/packs/`, add an
entry to `catalog.json`, and run `cargo test`: it fails with a message if a fingerprint
is wrong. The fingerprint is the file's SHA-256 (in PowerShell:
`Get-FileHash catalog\packs\x.plugin.json`, then write it in lowercase). Git is told not
to change line endings in `catalog/` (see `.gitattributes`), because that would change
the fingerprint.

**How it stays light.** The panel does nothing until you open it. Reading the catalog or
installing runs on a short thread that ends when it is done, so the window never
freezes and nothing runs in the background. The fingerprint check uses `sha2`, which
Servo already builds, so no new crates were added.

## 7. The catalog plan: what each planned plugin needs

These are the plugins you want in the catalog. For each: what it is in plain words, what
it would take, and whether it should be a plugin at all. "Hook" means the spot in the
browser's own code that we write once (section 1); "pack" means a data file; "native" means
Rust code compiled into the browser, switched on or off by a setting.

Good news found while planning: Servo 0.9 already has most of the hooks these need. It
lets the browser **look at every web request before it is sent and cancel it**
(`WebViewDelegate::load_web_resource`), **add CSS and scripts to pages**
(`UserContentManager`), **send traffic through a proxy** (the
`network_http(s)_proxy_uri` settings), and has a **built-in devtools server**
(`devtools_server_enabled`). So several items below are mostly "connect Servo's switch
to a setting", not "build it from scratch".

### Ad blocker (plugin: filter-list packs + one core hook)

- **What:** stops ads from loading.
- **How:** use Brave's open-source `adblock` crate (the engine Brave's own browser uses,
  version 0.13, MPL-2.0). It reads the standard filter lists (EasyList and friends). The
  browser asks it about each request through Servo's request hook and cancels the
  matching ones. Hiding leftover empty ad boxes ("cosmetic filtering") adds CSS through
  `UserContentManager` and can come second.
- **Plugin or core?** Split. The **engine** is a small core hook behind a setting (and
  behind a Cargo feature, so it costs nothing when off). The **filter lists** are packs
  (a new `filters` kind), so you can add, remove and update lists from the catalog.
- **Cost:** a new crate, a few MB of memory per big list, and a tiny check per request.
  Off by default would be pointless for most people, so "on with EasyList" is likely
  the right default once built.
- **Platforms:** all. **Risk:** low. **Effort:** medium. **Do it first.**

### Tracker blocker (same engine, different lists)

- **What:** stops trackers (analytics, fingerprinting scripts, "like" buttons that follow
  you around).
- **How:** the same `adblock` engine with privacy lists (EasyPrivacy, or Disconnect's
  list), plus a few cheap core switches: block third-party cookies and strip tracking
  parts from links (`utm_…`, `fbclid`).
- **Plugin or core?** Ships with the ad blocker: same hook, its own filter packs, its own
  on/off switch in the panel.
- **Platforms:** all. **Risk:** low. **Effort:** small once the ad blocker exists.

### Devtools (core switch, not a plugin)

- **What:** inspect a page's HTML, CSS, console and network.
- **How:** Servo has its own devtools server that speaks Firefox's debugging protocol.
  The browser only needs a setting that turns it on (`devtools_server_enabled`, listening
  on `127.0.0.1:7000`); you then connect from Firefox's `about:debugging` page. A catalog
  entry would just be the switch with instructions.
- **What is hard:** building our *own* devtools window inside the browser is a very
  large project (Chrome's and Firefox's took years). Not realistic; use Firefox's.
- **Platforms:** all. **Risk:** low if it only listens on your own computer and is off
  by default. **Effort:** small. Could even come before the ad blocker.

### Wallpaper Engine and Lively Wallpaper backdrop (built, first version)

- **What:** the wallpaper you already picked in Wallpaper Engine (or Lively Wallpaper)
  becomes the browser's own background: you see it on the new-tab page and softly
  through the tab strip and toolbar.
- **How to use it:** open **Plugins**, install **Wallpaper Engine backdrop** (or **Lively
  Wallpaper backdrop**) and click **Use**. **Turn off** goes back to the theme's
  colours. The **Theme** panel has a **Background** section too: pick Colours only,
  Picture (a file of your own, or drop a picture onto the window), Wallpaper Engine or
  Lively, and set the dimming, blur and how see-through the toolbar is.
- **How it finds your wallpaper:**
  - *Wallpaper Engine* (Steam): finds Steam (Windows registry, usual folders, every drive
    letter, or the folder in the `CUSTOM_BROWSER_STEAM` environment variable), including
    extra libraries listed in `libraryfolders.vdf`. It reads `config.json` in Wallpaper
    Engine's folder and takes the wallpaper picked for the monitor you last used. That
    entry names the wallpaper's *main file* (`scene.pkg`, an `.mp4`, ...), not its
    `project.json`; the browser reads the `project.json` in the same folder. Playlists
    use their first item.
  - If it cannot find the picture it says why (in the Theme panel, in the Plugins panel
    after **Use**, and in the console). `cargo run -- backdrop check` prints every step.
  - *Lively*: reads `WallpaperLayout.json` in `%LOCALAPPDATA%\Lively Wallpaper` (or the
    Microsoft Store version's folder), then that wallpaper's `LivelyInfo.json`.
  - Wallpapers are looked up when the browser starts, when you click **Use**, and when you
    click **Check again** in the Theme panel after changing your wallpaper.
- **What shows, honestly, per wallpaper type:**

  | Type | Wallpaper Engine | Lively | What the browser shows |
  | --- | --- | --- | --- |
  | Picture / GIF | (rare) | Picture, GIF | The picture itself, full size (a GIF's first frame) |
  | Video | Video | Video, video stream | Wallpaper Engine: **plays**, muted and looping, in a `--features media` build (see `docs/sound.md`); otherwise its preview picture. Lively: preview picture for now |
  | Web page | Web | Web, web audio | Its **preview picture** for now |
  | Scene | Scene | (none) | Its **preview picture**: scenes use Wallpaper Engine's own closed format, so only Wallpaper Engine can play them |
  | Program | Application | App, Unity, Godot | Its **preview picture**: these are programs only the wallpaper app should run |

  Preview pictures are small, so a little **Blur** in the Theme panel makes them look
  smooth instead of blocky.
- **Why it stays light:** the picture is found and decoded once, on a short thread, and
  shrunk to at most 1920 pixels (blur shrinks it more). After that it is a single texture
  drawn only when the window redraws anyway, so a still page still uses 0% CPU. It uses
  the `image` crate that Servo already builds, so nothing new is downloaded.
- **Pack format:** a `backdrop` pack holds the same data as `settings/backdrop.json`:

  ```json
  { "id": "wallpaper-engine", "kind": "backdrop", "backdrop": { "source": "wallpaper-engine" }, ... }
  ```

  `source` is `none`, `image` (with an `"image"` file path), `wallpaper-engine` or
  `lively`.
- **Video wallpapers (Wallpaper Engine, `media` build only).** A wallpaper of type
  Video plays as the background: muted, looping, 960 pixels wide (less with Blur) at 24
  frames a second, decoded by GStreamer (`src/backdrop_video.rs`). The preview picture shows
  until the first frame arrives and stays if the video can't play. The normal build has no
  GStreamer and keeps showing the preview. Cost: every video frame redraws the window, so
  expect some constant CPU while one plays; pick **None** or a still wallpaper to stop it.
  Still to do: pause when the window is hidden, and web wallpapers (a hidden Servo page).
  Scene wallpapers stay preview-only.
- **Platforms:** Wallpaper Engine and Lively are Windows apps. The Wallpaper Engine lookup
  also checks the usual Steam folders on Linux (for Proton installs); the Picture source
  works everywhere.

### Windhawk UI integration (Windows only)

- **What:** Windhawk is a Windows tool that changes how Windows and other programs look
  and behave by injecting small mods into them.
- **The honest catch:** Windhawk's UI mods change standard Windows controls (taskbar,
  Explorer, Win32/XAML windows). Our toolbar is drawn by egui, not by Windows controls,
  so most Windhawk mods will not affect it, and we should not add anything that injects
  code into the browser.
- **Realistic approach:** make the browser **follow the Windows look** that Windhawk
  users change: the Windows accent colour, light/dark mode, the Mica backdrop and the
  title bar. That is a native "Follow Windows" option in the theme layer (reads Windows
  settings, writes tokens). A Windhawk mod author can also restyle the browser simply by
  writing `theme/tokens.json`, which already reloads live. A catalog entry could list
  Windhawk mods known to work well alongside it.
- **Risk:** low. **Effort:** small to medium.

### Linux ricing UI integrator (Linux only)

- **What:** "ricing" is styling your Linux desktop. This makes the browser match it
  automatically.
- **How:** read the colours your desktop tools already produce and turn them into
  tokens: pywal / wallust (`~/.cache/wal/colors.json`), matugen, GTK and KDE colour
  schemes, and the Hyprland / Sway / i3 configs. Then watch those files, so the browser
  re-colours when you change your wallpaper. Also follow the desktop's light/dark
  setting (the freedesktop "color-scheme" setting).
- **Plugin or core?** A small native module, Linux only, off unless you turn it on. It
  only *writes tokens*, so it reuses the theme system and its live reload. Later, the
  mapping rules ("pywal colour 4 becomes the accent") can be a pack so people can share
  their own.
- **Risk:** low. **Effort:** small for pywal, medium to cover many desktops.

### VPN (hard; start with a proxy setting)

- **What:** sends the browser's traffic through another server, so websites see that
  server's address instead of yours.
- **The honest part:** a VPN needs a **server**. A plugin cannot give you one; you need
  a VPN provider (or your own server). A full system VPN also needs an admin-installed
  network driver, which a browser should not do.
- **Realistic approach, in steps:**
  1. **Proxy setting (core, small):** Servo already supports an HTTP/HTTPS proxy. Expose
     it as a setting. Most VPN apps and providers offer a proxy, so this covers a lot.
  2. **WireGuard pack (later, native):** you add your provider's WireGuard `.conf` file
     as a pack. The browser runs a WireGuard tunnel in user space (for example with
     Cloudflare's `boringtun` crate) only while it is open, and points its proxy setting
     at it. No driver, no admin rights, only the browser's traffic.
- **Risks:** leaks (DNS lookups or other traffic that skips the tunnel), keeping crypto
  code up to date, and users trusting it more than they should. It must be native code,
  never a sandboxed or third-party plugin. **Effort:** step 1 small, step 2 large.

### Agentic AI integration (hard; last)

- **What:** an AI model reads pages and does things for you (summarise, fill forms,
  click through steps).
- **What it needs:** reading page text (Servo can run a script in the page and return
  the result), sending that text to a model (your own API key for a hosted model, or a
  local one such as Ollama), and, for real "agent" actions, clicking and typing in pages.
- **The honest risks:** this is the most powerful permission a plugin could have.
  Web pages can contain hidden text that tries to hijack the AI ("prompt injection"), so
  an agent that can act must ask you before anything important (logging in, buying,
  sending). It also sends what you read to whoever runs the model.
- **Realistic approach:** wait until the permission system (stage 5) exists. Start with
  a read-only "ask about this page" button that only runs when you click it, then add
  actions one at a time, each needing your confirmation. Built as a WASM mod with the
  `page-content` and `network` permissions, or as an optional native module.
- **Effort:** large. **Do it last.**

### Not plugins: built into the browser

- **Resource limiter (core, being built in another thread).** Caps on memory and CPU,
  and pausing background tabs. It belongs in the core because it must work even with
  no plugins installed, and plugins must not be able to turn it off. Plugins will be
  *subject* to it (it is the plan's `HardwareBudget` hook).
- **Custom UI creator (core, planned).** The next step after the visual theme editor.
  Today the editor changes colours and sizes. The UI creator would also let you change
  the **layout**: move, hide or reorder toolbar buttons, put tabs on the side or the
  bottom, choose which buttons exist, and save the result as a `layout` section next to
  the tokens. A layout plus tokens can then be shared as a `theme` pack in the catalog,
  so the creator and the marketplace feed each other. Building it means the toolbar
  is drawn from a list of parts instead of fixed code, which is a medium-sized change to
  `chrome.rs`; best done after the bookmarks and drawing-speed work has settled.

### Recommended build order

Cheapest and most useful first:

1. **Devtools switch.** Tiny: one setting that turns on what Servo already has.
2. **Ad blocker + tracker blocker.** The biggest everyday win; one engine, filter lists
   as packs, so it also proves out the "pack kind + core hook" pattern.
3. **Proxy setting.** Small, and the first half of the VPN.
4. **Backdrop packs: built.** Next for them: moving (video and web) wallpapers, and
   optionally Windows 11's Mica look so the desktop itself shows through.
5. **Follow Windows look (Windhawk-friendly) and the Linux ricing integrator.** Both
   just write tokens, so they are small once the theme layer has a "follow the system"
   mode.
6. **Custom UI creator** (core), after the toolbar work settles.
7. **WireGuard VPN pack.** Large and security-sensitive.
8. **WASM mods with permissions, then the AI agent** on top of them.

The resource limiter is not in this list because it is core work already under way.

## Themes panel: your themes, wallpaper themes and fonts

The toolbar's Theme button opens a panel with tabs:

- **Themes**: "Save as new theme" stores the current colours, sizes and background as a
  `my-<name>.plugin.json` theme pack in the plugins folder. There is no limit on how many.
  Use, Update (replace with the current look) and Delete (asks twice) each one. A theme pack
  may carry an optional `backdrop` part, which is how a saved theme remembers its background.
- **Picture**, **Wallpaper Engine**, **Lively**: backgrounds. Each wallpaper the app has is
  listed as a theme you can switch to (`"item"` in `settings/backdrop.json` names the
  wallpaper; empty means "follow the app's current wallpaper"). Lists are plain text, read
  once on a short-lived thread when the tab opens.
- **Fonts**: kept apart from the UI themes in `settings/fonts.json` and
  `settings/fonts/<name>.json` (saved sets, unlimited): font file, text colour, text
  background (behind typed text) and text size. See `src/fonts.rs`.
- **Edit**: the design tokens of the part you clicked (as before).
