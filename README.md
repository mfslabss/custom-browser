# custom-browser

A (hopefully) small web browser built on the [Servo](https://servo.org) engine, with its toolbar drawn
by egui.

for people who care about looks over all, and some more

## Run it

You need Rust (install it from <https://rustup.rs>). Then, in this folder:

```
cargo run
```

The first build downloads and compiles Servo, which takes a while (10 to 30 minutes is
normal). Later runs start in seconds. To open a page straight away:
`cargo run -- https://servo.org`.

## Using it

- **Address bar**: click it (or press Ctrl+L), type an address like `servo.org` or some
  search words, and press Enter. Words that aren't an address are searched (see below).
- **Back, forward, reload**: the buttons left of the address bar, or Alt+Left, Alt+Right
  and F5 (Cmd+[, Cmd+] and Cmd+R on a Mac). The mouse's side buttons work too.
- **Tabs**: `+` or Ctrl+T opens a tab, click a tab to switch, `×`, a middle click or Ctrl+W
  closes it. Ctrl+Tab and Ctrl+Shift+Tab move between tabs. Links that open in a new
  window open in a new tab.
- **Pages**: click, scroll and type in pages as usual. Ctrl with `+` and `-` (Cmd on a
  Mac) makes the page bigger or smaller, and Ctrl+0 puts it back to normal size.
- **What works yet**: see [docs/readiness.md](docs/readiness.md) for which everyday
  sites and features work, and what's planned next.
- **Plugins**: click **Plugins** (or press Ctrl+Shift+P) to install and switch themes and
  search engines from the catalog. See [docs/plugins.md](docs/plugins.md).
- **Bookmarks**: click the star at the end of the address bar (or press Ctrl+D) to save
  the page; click it again to remove it. **Bookmarks** in the toolbar (Ctrl+Shift+O) lists
  them: click one to open it, middle-click or Ctrl+click for a new tab, `×` to delete it.
- **History**: every web page you open is remembered. **History** in the toolbar (Ctrl+H,
  Cmd+Y on a Mac) lists them, most recent first, with a **Clear history…** button.
- **Passwords**: click **Passwords** (or press Ctrl+Shift+K) to keep your logins in an
  encrypted vault on this computer, locked with a master password. Copy a password, or
  click **Fill** to type it into the page's login form. See
  [docs/password-manager.md](docs/password-manager.md), including what it does and doesn't
  protect you from.

- **Downloads**: click a link to any kind of file (ZIP, EXE, ISO, PDF, Word, HEIC, MKV...)
  and it is saved to your Downloads folder. **Downloads** in the toolbar (Ctrl+J,
  Cmd+Shift+J on a Mac) shows them with progress, Pause, Resume, Cancel, Open, Show in
  folder and a preview. See [Downloads](#downloads) below.

## Downloads

Files go to your system's Downloads folder (`C:\Users\<you>\Downloads` on Windows). To
use another folder, click **Change** in the Downloads panel, or edit
`settings/downloads.json` (`"folder": ""` means the Downloads folder).

- **Any file type downloads.** Servo itself can't save files (it shows "Unknown content
  type"), so the browser does it: addresses that look like files are checked with the
  server before the tab opens them, a tab that ends up on Servo's "Unknown content type"
  page goes back and saves the file instead, and links with the `download` attribute
  (including files a page makes itself, like a CSV export) are saved too. Pages, plain
  text, JSON and pictures Servo can draw still open in the tab, as in other browsers.
- **Big files** are written to disk as they arrive (`name.part` until done), never held in
  memory. **Pause** and **Resume** continue where they stopped, even after closing the
  browser, when the server supports it; otherwise Pause is greyed out.
- **Names** come from the server (`Content-Disposition`, including non-English names), the
  link, or the address. An existing file is never overwritten: you get `name (1).zip`.
- **Safety**: nothing is ever opened or run automatically. Programs, scripts, installers,
  disk images and Office files with macros are marked with a warning and need a second
  click (**Open anyway**). Finished files get the "downloaded from the internet" mark, so
  Windows SmartScreen and macOS Gatekeeper still check them. **SHA-256 fingerprint** in the
  preview lets you compare a file with the checksum a site publishes.
- **Preview** (click **Preview** on a finished download): pictures (PNG, JPEG, GIF, WebP,
  BMP, ICO, TIFF), text and code (TXT, Markdown, CSV, JSON tidied, XML, SVG source, logs,
  scripts), ZIP-based files list their contents (ZIP, APK, JAR, EPUB...) and Word,
  PowerPoint, Excel, OpenDocument and EPUB files also show their text. PDFs show their
  page count and title, MP4/MOV/M4A their length and picture size, HEIC/AVIF their picture
  size, WAV/FLAC their length. Everything else gets a card with its type, size and origin.

The list of downloads is kept in `data/downloads.json`.

## Where your bookmarks and history are kept

In two small files in the `data` folder, next to where you start the browser:
`data/bookmarks.json` and `data/history.json`. They are plain text, nothing is sent
anywhere, and git ignores them. History keeps the latest 5000 pages. To keep them somewhere
else, set the `CUSTOM_BROWSER_DATA` environment variable to a folder. If a file gets
damaged, the browser moves it aside to `*.json.broken` and starts a new one, so nothing is
lost silently.

Websites' cookies and saved data (what keeps you signed in) are in `data/servo`. They are
written when you close the browser window, so sign-ins survive a restart.

## Drawing speed

Pages are painted on the graphics card and copied into the window once per new page
frame, and only when the page actually changed. To see what each frame costs, run with
`CUSTOM_BROWSER_FRAME_STATS=1` (in PowerShell: `$env:CUSTOM_BROWSER_FRAME_STATS=1;
cargo run -- bench/animation.html`). `bench/animation.html` is a page that moves all the
time, for testing. If pages look wrong or blank on your graphics card, set
`CUSTOM_BROWSER_RENDERER=software` to paint them on the CPU instead (slower).

## Changing the look

All toolbar colours and sizes are in [`theme/tokens.json`](theme/README.md), and changes
show up while the browser is running. To change them visually, click **Theme** in the
toolbar (or press Ctrl+Shift+E), click a tab, button or the address bar, and pick new
colours and sizes; they are saved to the file for you.

At the bottom of the Theme panel, **Guides** links to Microsoft's and Apple's official
guides for changing the mouse pointer itself (the pointer belongs to the operating system,
not the browser). The links open in a new tab.

## Keeping it light

The browser limits how much CPU and memory it uses. Click **Limits** in the toolbar (or
press Ctrl+Shift+L) to change the limits while browsing; changes work straight away and
are saved to [`settings/limits.json`](settings/limits.json). Every limit has an on/off
switch:

- **Frame rate**: pages animate at most 60 frames a second (Servo's own clock runs at
  120), 15 while another window is in front, and not at all while the window is minimised.
- **Tabs**: at most 5 tabs stay loaded, and tabs you haven't looked at for 15 minutes go
  to sleep. A sleeping tab's title is faded; click it and the page loads again (its
  back/forward history starts afresh). Tabs playing sound or video stay awake.
- **Helper threads**: Servo uses at most 2 threads per worker pool (needs a restart).
- **Page script memory**: off by default; caps each page's JavaScript memory.

The window title shows the browser's memory and CPU use (switch it off in the panel). To
use a different limits file, set the `CUSTOM_BROWSER_LIMITS` environment variable to its
path.

To see what the browser is using right now, click **Usage** in the toolbar (or press
Ctrl+Shift+U). A small window shows total memory and CPU with a two-minute graph, the frame
rate, each tab's state (active, awake or asleep) and roughly how much memory its page
uses, and how close each limit is to its cap. Nothing is measured while it is closed.

## Dropdowns and page pop-ups

Dropdown lists in pages (`<select>`) open as a list under the box, and the small boxes
pages can ask for are drawn over the page: messages (`alert`), OK/Cancel questions
(`confirm`), text questions (`prompt`, with OK and Cancel buttons) and "Leave this page?"
(Stay or Leave). Each box says which site it comes from, so it can't pass for the
browser's own question. A page that shows too many boxes in a row is blocked on its own,
and from the second box on you can tick "Don't let this page show more pop-ups"; the
blocked note at the top right has an "Allow again" button.

The switches are in the **Pages** section at the bottom of the Limits panel and saved to
[`settings/pages.json`](settings/pages.json) (or the file named by `CUSTOM_BROWSER_PAGES`):

- **Open dropdown lists** and **Show page pop-ups**: on by default. Off: dropdowns do
  nothing and boxes are never shown (answered Cancel; leaving a page is always allowed).
- **Experimental web features**: off by default. Turns on features Servo calls
  experimental (lazy-loading pictures, offline web-app storage, script-made fonts and
  animations, newer CSS layout, editor buttons). Some sites work better; a few pages may
  look wrong or crash their tab. Applies to pages loaded afterwards.

`test-pages/popups.html` has one of each to try.

## Choosing the search engine

Searches from the address bar and the start page's box go through the browser's own
small search layer (`src/search.rs`). Which search engine it uses is set in
[`settings/search.json`](settings/search.json):

```json
{
  "name": "DuckDuckGo",
  "url": "https://duckduckgo.com/html/?q={query}"
}
```

Put any search engine's address there, with `{query}` where the search words go, and
restart the browser. For example `https://www.startpage.com/do/search?q={query}`. If the
file has a mistake, the browser says so in the terminal and uses DuckDuckGo. To use a
different file, set the `CUSTOM_BROWSER_SEARCH` environment variable to its path.

## License

This project's own code is under the [MIT License](LICENSE): you can use, copy, change and
share it, as long as you keep the copyright and license notice.

It is built on [Servo](https://servo.org), which is under the
[Mozilla Public License 2.0](https://www.mozilla.org/MPL/2.0/), and on other crates with
their own licenses (mostly MIT or Apache-2.0). Using Servo as a library does not change this
project's license. If you share a built copy of the browser, you also need to include the
license notices of Servo and the other crates, and tell people where to get Servo's source
code (for example, its page on crates.io or GitHub). If you change Servo's own files, those
changes stay under the MPL and must be shared too.
