# Plugins and the marketplace: design

This is the plan for plugins and the plugin marketplace. It follows the project plan
("Core ships traits only. User installs what they need." and "Marketplace: files, not
code") and the rule that the browser stays as light as possible.

Short version: start with plugins that are **just data files** (a theme, a search engine),
installed by a small command, with **no plugin code running inside the browser**. Add a
free catalog on GitHub next. Leave real code plugins (WASM) for much later.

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
| `NetworkFilter` | filter list (EasyList format), run by adblock-rust | Stage 4 |
| `ContentMutator` | declarative mod (.yml), e.g. "make this site dark" | Stage 4 |
| `ProxyRouter` | WireGuard `.conf` file | Stage 4 |
| `AudioPolicy`, `UsagePolicy`, `HardwareBudget` | small settings files | Stage 4 |
| backgrounds, sounds, icons | media files (.glsl, .mp4, .png, .svg, .ogg) | Stage 4 |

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
| **1** | Theme and search packs as JSON, `plugins/` folder, `plugin` command: list, install from a file or `https://` address, use, remove | Small, no new crates | **Built** (this PR) |
| 2 | Free catalog on GitHub: `plugin search`, `plugin install <id>` with fingerprint check, `plugin update` | Small | Designed |
| 3 | A "Plugins" panel inside the browser to browse, install and switch packs with clicks | Medium | Designed; wait until the toolbar work settles |
| 4 | More pack kinds, each with its hook in the browser: filter lists (adblock-rust), backgrounds, sounds, icons, declarative mods (.yml), WireGuard `.conf`; `.zip` packs | Medium per kind | Designed |
| 5 | Code mods in a WASM sandbox with a permission list; signed catalog entries | Large | Only if packs are not enough |

Recommendation: finish stage 1, then build stage 2 (the catalog) next, since it is small
and makes it a real marketplace. Stage 3 waits for the bookmarks/history toolbar work to
land so the panel fits in with it.

## 6. Using stage 1

From the `custom-browser` folder (PowerShell or Command Prompt):

```
cargo run -- plugin install docs/plugin-examples/midnight.plugin.json
cargo run -- plugin use midnight
cargo run -- plugin list
cargo run
```

`plugin install` also takes an `https://` address of a `.plugin.json` file. To go back to
the look you had before your first pack, copy `theme/tokens.backup.json` over
`theme/tokens.json`. `plugin remove midnight` deletes the installed pack but does not
change the active look. The search engine pack is used once the search layer (from the
browsing basics work) is on `main`; until then it only writes `settings/search.json`. The two example
packs are in [`docs/plugin-examples/`](plugin-examples/).
