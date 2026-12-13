# Exporting pages to note apps

The **Note export** plugin adds an **Export** button to the toolbar. It sends the page you
are on, or just the text you selected, to a note app as clean Markdown: the title, the
page's address, the date and the text (headings, lists, links, bold and code kept). For
Markdown files it can also save a screenshot of the page next to the note.

It stays light: nothing runs until you press Export. Reading the page is one small script
run inside it, and each send is one short task that ends as soon as it is done. No new
libraries were added to the browser.

## Turning it on

1. Click **Plugins** in the toolbar (or press Ctrl+Shift+P).
2. Find **Note export**, click **Install**, then **Use**.
3. An **Export** button appears in the toolbar (shortcut Ctrl+Shift+S, Cmd+Shift+S on a
   Mac). Remove the plugin in the Plugins panel to hide it again.

From the command line the same is `cargo run -- plugin install note-export` and then
`cargo run -- plugin use note-export`.

## Using it

1. Open a page. To send only part of it, select that text first.
2. Click **Export**. A panel opens on the right showing what will be sent. If you select
   other text afterwards, click **Read again**.
3. Click **Save**, **Send** or **Copy** next to an app. Apps that need a folder, a vault
   name or a token have a **Settings** button; fill that in once and it is remembered.

## How each app is supported

The 20 apps below are the most used note apps in late 2026 (across Windows, Mac, phones
and the web). There are five ways a browser can hand a note to an app, from most to least
automatic:

- **API**: the app has an official way for programs to create notes. Fully automatic,
  usually needs a token you make in the app once.
- **App link**: the app registers a link such as `obsidian://new?...` that opens it with a
  new note. Automatic, but the app must be installed, and very long pages are shortened
  (Windows limits links to about 2,000 characters; the full note is then put on your
  clipboard so you can paste over it).
- **Folder**: the app keeps notes as Markdown files in a folder, so saving a `.md` file
  there is the note.
- **Email in**: the app gives you an address that files whatever you email to it. The
  browser opens your mail program with the email ready; you press Send.
- **Clipboard**: the app has no way in at all. The browser copies the note and you paste
  it (Ctrl+V).

| # | App | How the plugin sends to it | Works | Notes |
| --- | --- | --- | --- | --- |
| 1 | Notion | API (`POST /v1/pages` with Markdown) | Fully | Make an internal integration at notion.so/my-integrations, copy its token, then on the page that should hold your notes open the ••• menu > Connections and add the integration. Paste that page's link in Settings. |
| 2 | Obsidian | App link (`obsidian://new`), or Folder | Fully | Type your vault's name in Settings. Or use **Markdown folder** with your vault folder, which also keeps the screenshot. |
| 3 | Microsoft OneNote | Email in (`me@onenote.com`) | Partly | Allow your email address once at onenote.com/EmailToOneNote; notes land in your default section. The API (Microsoft Graph) needs an Azure app registration and sign-in flow, which is too heavy for now. |
| 4 | Evernote | Email in (your Evernote address) | Partly | Paid plans only; the address is in Evernote's settings. Evernote's API needs a developer key that Evernote must approve, so it is not used. |
| 5 | Apple Notes | `osascript` (built into macOS) | Fully, Mac only | macOS asks once whether the browser may control Notes. Not shown on Windows or Linux, where Apple Notes has no way in (paste on icloud.com instead). |
| 6 | Google Keep | Clipboard | Paste only | Keep's API is only for company Google Workspace accounts, not personal ones. |
| 7 | Joplin | API (Web Clipper service on your computer) | Fully | In Joplin: Tools > Options > Web Clipper > Enable, then copy the token into Settings. Joplin must be open. Uses port 41184. |
| 8 | Logseq | Folder (the graph's `pages` folder) | Fully | Pick the `pages` folder inside your graph. Logseq picks up new files on its own (or use Re-index). |
| 9 | Samsung Notes | Clipboard | Paste only | No API, no app link, no import folder. |
| 10 | Goodnotes | Clipboard | Paste only | A handwriting app; paste into a text box. |
| 11 | Notability | Clipboard | Paste only | A handwriting app; paste into a note. |
| 12 | Bear | App link (`bear://x-callback-url/create`) | Fully, Mac/iPhone/iPad only | Bear only exists on Apple devices, so it is hidden on Windows and Linux. |
| 13 | Simplenote | Clipboard | Paste only | No public API. Turn on Markdown for the note after pasting. |
| 14 | Standard Notes | Clipboard, or Folder then import | Paste only | Notes are end-to-end encrypted, so no outside program can add one. It can import `.md` files. |
| 15 | Zoho Notebook | Clipboard | Paste only | No public API for creating notes. |
| 16 | Craft | App link (`craftdocs://createdocument`) | Fully | Needs the space ID: in Craft use Copy Deeplink on any document and copy the `spaceId=` part. |
| 17 | Roam Research | Clipboard | Paste only | Roam keeps headings and links when you paste. Its API works per graph with a special token and is left for later. |
| 18 | Anytype | API (local, on your computer) | Fully | In Anytype: Settings > API Keys > Create new, paste it in Settings, and the space ID. Anytype must be open. Uses port 31009. |
| 19 | Capacities | API (beta) | Fully, Pro plan | Saves the page as a weblink with your note attached. Token from Settings > Capacities API; also needs the space ID. |
| 20 | UpNote | App link (`upnote://x-callback-url/note/new`) | Fully | UpNote must be installed. |

Also in the list: **Markdown folder** (any folder; works for Typora, Zettlr, and for
importing into Joplin, Bear, UpNote and Standard Notes) and **Clipboard (any app)**.

In short: **10 apps fully automatic** (Notion, Obsidian, Joplin, Logseq, Anytype,
Capacities, Craft, UpNote, plus Apple Notes and Bear on Apple devices only), **2 by email**
(OneNote, Evernote), and **8 paste only** (Google Keep, Samsung Notes, Goodnotes,
Notability, Simplenote, Standard Notes, Zoho Notebook, Roam). The paste-only ones are not
a missing feature in the browser: those apps offer no way in for an outside program (Roam
has an API, but it needs a per-graph token setup that is left for later).

## Where your settings and tokens go

- Folders, vault names and space IDs are kept in `data/notes.json`. The `data/` folder is
  yours and Git ignores it, so it never goes into the repository.
- **Tokens never go in a plain file in the project.** They go into the operating system's
  own password store:
  - Windows: **Credential Manager** (search "Credential Manager" in the Start menu, then
    Windows Credentials; entries start with `custom-browser:notes-`).
  - macOS: the login **Keychain** (through the built-in `security` tool). The tradeoff:
    while the token is being saved it is passed as an argument, so for that instant other
    programs running as you could see it.
  - Linux: your keyring (GNOME Keyring or KWallet) through `secret-tool` from the
    `libsecret-tools` package. If that is not installed, the token is saved in
    `data/notes-tokens.json` with permissions so only your user can read it, and the panel
    says so.
- **Forget** in an app's Settings deletes its token.

## Safety

- The app list comes from a plugin pack, which is data only. A pack can only pick one of
  the ways listed above; it cannot run programs. App links are limited to a fixed list of
  note apps (`obsidian:`, `bear:`, `upnote:`, `craftdocs:`, `logseq:`), so a pack can never
  open a `file:` path or another program's link.
- Links are handed to the system as one value, never through a command shell, so nothing
  on a page can turn into a command. Apple Notes gets the title and text as separate
  values for the same reason.
- API calls go only to the app's own `https://` address, or to your own computer for Joplin
  and Anytype.
- The capture script only reads the page. It does not change it or send anything.

## Limits worth knowing

- There is no folder picker window (that would mean a new library); type or paste the
  folder path, for example `C:\Users\you\Documents\Obsidian Vault`.
- Images inside the page are kept as links to where they are on the web, not downloaded.
- App links have a size limit, so on Windows long pages are shortened there (with the full
  note on the clipboard). Folder, API and clipboard exports are never shortened below
  about 190,000 characters.
- The capture reads what the page shows. Pages that build their text in odd ways (canvas,
  some web apps) may give little text; selecting the text first usually helps.
