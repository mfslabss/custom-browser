# How close is it to an everyday browser?

Checked 13 December 2026, on `main` with Servo 0.9.0 (released 11 December 2026).

## The short answer

It is good for **reading**: search results, Wikipedia-style articles, docs, blogs, package
sites and most news text show up looking right, links and tabs work, you can type into
pages, and the toolbar has bookmarks, history and themes. It is **not yet a Chrome
replacement**, mainly because:

- **Video and sound don't play at all** (so no YouTube).
- **Dropdown menus in pages don't open**, and **pop-up questions** ("Are you sure?") are
  answered "Cancel" for you without being shown.
- **You can't attach or upload files**, there's **no right-click menu**, and **no Find
  (Ctrl+F)**.

The first four items on the list at the end are work in this repo and would make it a
usable daily browser for reading, searching, GitHub, simple webmail and news. Video,
YouTube, video calls and Netflix-style sites depend on Servo itself and won't be fixed by
us soon.

## How this was tested

The test machine can only reach a few websites (most of the internet is blocked there).
So the check used three things:

1. **Real sites it could reach**: pypi.org, crates.io and nodejs.org rendered correctly;
   gitlab.com mostly (one big panel stayed blank). github.com loaded but without its
   styling, because the test machine blocks GitHub's style server; that says nothing about
   GitHub on a normal connection.
2. **Test pages written for this**, run in the browser, checking each web feature one by
   one (results below), and clicking, typing, right-clicking and zooming in them.
3. **Servo's own release notes** and its code, for what the engine supports.

Sites like YouTube, Reddit, Wikipedia and webmail could not be opened from the test
machine; what's said about them below comes from the feature tests and Servo's notes, so
please try them on your PC.

## What works, partly works, or doesn't

Ranked by how much it would hurt everyday use. **Cost** is the realistic size of the fix:
**small** (an evening or so), **medium** (a few days), **upstream** (needs Servo itself to
add it; we can only wait or help them).

| # | Feature | Status | What you'd notice | Cost |
|---|---|---|---|---|
| 1 | Video and audio | ❌ Doesn't work | No video or sound anywhere. Servo can play video only when built with GStreamer, which we don't, and it would need a large extra install on Windows. | Medium for basic video, but makes the browser much heavier |
| 2 | YouTube, Twitch, most streaming | ❌ Doesn't work | These also need "Media Source" streaming, which Servo doesn't have even with GStreamer. | Upstream |
| 3 | Dropdowns (`<select>`) in pages | ❌ Doesn't work | Clicking a dropdown does nothing: country pickers, sort menus, settings pages. Servo asks the browser to draw the list, and we don't yet. | Small to medium |
| 4 | Pop-up questions (`alert`, `confirm`, `prompt`) | ❌ Hidden | Never shown. "Are you sure?" is answered **Cancel** for you, so some delete or leave buttons silently do nothing. | Small |
| 5 | Staying signed in after a restart | ✅ **Fixed in this change** | Sites forgot your logins every time the browser closed. Cookies and site storage are now kept in `data/servo`. | Done |
| 6 | Attaching / uploading files | ❌ Doesn't work | "Choose file" does nothing: no email attachments, no uploads. | Medium |
| 7 | Right-click menu | ❌ Missing | No "Open in new tab", "Copy link", "Save image". (Middle-click on links does open a new tab.) | Medium |
| 8 | Find in page (Ctrl+F) | ❌ Missing | Servo 0.9 has no built-in find, so we'd have to build our own. | Medium, easier once Servo adds it |
| 9 | Zoom (Ctrl + / − / 0) | ✅ **Fixed in this change** | Ctrl with +, − and 0 now zoom the page, in the same steps as Chrome. | Done |
| 10 | Modern-site features switched off in Servo | ⚠️ Partly | IntersectionObserver (lazy-loading images, endless scrolling) and IndexedDB (offline storage for web apps like webmail) are off by default in Servo 0.9, so some images never appear and some apps refuse to load. They can be switched on; Servo calls them experimental. | Small to switch on; stability is upstream |
| 11 | Bot checks (Cloudflare "verify you are human") | ❌ Doesn't pass | Servo 0.9 shows the check but it never passes, so some sites stay blocked. | Upstream |
| 12 | Newer CSS (`:has()`, container queries) | ⚠️ Missing | Some modern layouts look off. | Upstream |
| 13 | Typing in pages | ✅ Works | Typing, selecting and Ctrl+A in text boxes work. Enter on Windows was fixed earlier. Typing Chinese/Japanese/Korean (IME) isn't wired up. | IME: medium |
| 14 | Copy and paste | ⚠️ Probably works | Servo's built-in clipboard is on; it couldn't be checked on the test machine. | — |
| 15 | Links that open new windows | ✅ Works | They open as new tabs. | — |
| 16 | Tabs, back/forward, reload, bookmarks, history | ✅ Works | | — |
| 17 | Cookies, local storage, workers, WebSockets | ✅ Works | | — |
| 18 | Downloads | 🔧 Being built | In an open pull request. | — |
| 19 | Password filling | 🔧 Being built | In an open pull request. | — |
| 20 | HTTP sign-in boxes (the browser's own username/password prompt) | ❌ Missing | Rare on normal sites; common on routers and some work tools. | Small |
| 21 | Error pages | ⚠️ Plain | A failed load shows one line of plain text. | Small |
| 22 | A tab crashing | ⚠️ Not handled | The tab just stops; nothing says it crashed. | Small |
| 23 | Fullscreen | ⚠️ Not handled | Pages can't go fullscreen. Matters mostly for video, which doesn't play anyway. | Small |
| 24 | 3D graphics (WebGL / WebGPU) | ❌ Off | Not built in. 3D maps, web games and some charts won't draw. Can be built in at the cost of a bigger, slower build. | Medium |
| 25 | Video calls (Meet, Zoom web, Discord calls) | ❌ Doesn't work | Servo has no WebRTC or camera access. | Upstream |
| 26 | Protected video (Netflix, Spotify web, Disney+) | ❌ Never, for now | Needs DRM, which Servo doesn't plan. | Upstream |
| 27 | Printing | ❌ Missing | Servo 0.9 has no printing. | Upstream |
| 28 | Web notifications, offline web apps (service workers) | ❌ Off | Off in Servo 0.9. | Upstream |

## Your likely daily sites

| Site | Expect | Why |
|---|---|---|
| Search (DuckDuckGo, the default) | ✅ Works | Servo has rendered DuckDuckGo properly since version 0.5. |
| Wikipedia | ✅ Should work well | Mostly plain pages. Not reachable from the test machine. |
| GitHub | ⚠️ Reading yes, doing less so | Reading code, issues and pull requests should work. Dropdown menus, file uploads and "Are you sure?" questions won't. |
| News sites | ⚠️ Text yes, extras no | Articles read fine. Some lazy-loaded images may not appear (#10), videos won't play, and Cloudflare-protected sites may block you. |
| Reddit | ⚠️ Partly | A heavy app; reading likely, endless scrolling and media likely broken (#1, #10). |
| Webmail | ⚠️ Read and write, no attachments | Servo has shown Gmail since mid 2025. Attachments (#6), dropdowns (#3) and confirm questions (#4) are the gaps. Some providers may refuse an unfamiliar browser. |
| YouTube | ❌ No | No video in Servo builds like ours, and no streaming support in Servo at all (#1, #2). |

## What to build next, in order

Each one is a separate, fairly small piece of work, and none adds weight to the browser.

1. **Dropdowns and pop-up questions** (#3, #4). Servo already asks the browser to show
   them; we draw a small list or box with egui and send back the answer. Biggest win for
   the least code.
2. **A switch for Servo's experimental features** (#10): IntersectionObserver first, then
   IndexedDB, off/on in the Limits-style settings file, so you can try them on your PC and
   turn them off if a site misbehaves.
3. **File upload** (#6): let "Choose file" open a file chooser.
4. **Right-click menu** (#7): open link in new tab, copy link, copy, paste, save image.
5. **Find in page** (#8): Ctrl+F with a small search bar.
6. *Later, only if you want it:* **video and sound** (#1). This means building Servo with
   GStreamer and installing GStreamer on your PC. It makes the browser noticeably heavier
   and still won't play YouTube, so it's worth deciding on deliberately.

After 1 to 5, it should feel like a usable everyday browser for reading, search, GitHub,
news and webmail. Video sites, calls and streaming services will still need Chrome or
Firefox until Servo catches up.

## Sources

- Servo blog (release notes up to 0.9.0): <https://servo.org/blog/>
- Servo's list of experimental features: <https://book.servo.org/design-documentation/experimental-features.html>
- Servo renders Gmail and Google Chat (heise, 2025): <https://heise.de/-10380610>
- Servo 0.5 renders DuckDuckGo properly (Phoronix): <https://phoronix.com/news/Servo-0.5-Released>
- Servo 0.9.0 source on crates.io: which features are on by default, and which page
  controls the browser has to draw itself (`WebViewDelegate::show_embedder_control`).
