# Password manager

The browser keeps your logins in one encrypted file on your computer. You open it with a
master password. Nothing is synced, uploaded or sent anywhere, and there is no account.

This page explains how it works, what it protects you from, and what it does not.

## Using it

- Click **Passwords** in the toolbar (or press Ctrl+Shift+K, Cmd+Shift+K on a Mac).
- The first time, pick a master password (at least 12 characters; a few unrelated words
  work well) and click **Create vault**. **It cannot be recovered.** If you forget it, the
  saved logins are lost; delete `data/passwords.vault` to start again with an empty vault.
- After that, type the master password and click **Unlock**.
- **Add** a login (site, username, password, notes), or **Edit**, **Delete** and
  **Search** them. **Generate** makes a strong random password.
- **Copy password** puts it on the clipboard. The clipboard is emptied again after 30
  seconds (changeable), if it still holds that password.
- On a site you have a login for, the panel shows it under **On this page**. Click
  **Fill** to type it into the page's login form. Nothing is ever filled in by itself.
- After typing a login into a page, click **Save login from page** to save it (or update
  the saved password for that username).
- The vault locks itself after 5 minutes without using the panel (changeable, 0 = never),
  when you click **Lock**, and when the browser closes.
- **Settings** in the panel: auto-lock time, clipboard time, change the master password,
  import a CSV file from another password manager, and make an encrypted backup.

## How it is built

| Part | What it uses | Why |
| --- | --- | --- |
| Master password → key | **Argon2id** (`argon2` crate), 64 MiB memory, 3 passes, 1 lane, random 16-byte salt | Memory-hard: each guess at your master password costs an attacker 64 MiB and real time, which makes guessing on graphics cards and custom chips expensive. These are the RFC 9106 recommended settings and above the OWASP minimum. |
| Encryption | **XChaCha20-Poly1305** (`chacha20poly1305` crate), fresh random 24-byte nonce on every save | Authenticated encryption: the file can't be read without the key, and any change to it (even one bit, including the header) is detected and refused. The long nonce means random nonces never repeat in practice. |
| Randomness | The operating system's secure random source (`getrandom`) | Salts, nonces and generated passwords. |
| Wiping memory | `zeroize` | The key, the logins, the master password fields and the decrypted file contents are overwritten when they are no longer needed (on lock, on close, after use). |

All cryptography comes from the [RustCrypto](https://github.com/RustCrypto) project's
crates, which are widely used and have had independent security audits. Nothing is home-made.

The file, `data/passwords.vault` (or in the folder named by `CUSTOM_BROWSER_DATA`), is:

```text
"CBVAULT\0" | format 1 | kdf 1 (Argon2id) | memory KiB | passes | lanes | salt (16) | nonce (24) | ciphertext + tag
```

Everything before the ciphertext is authenticated too. The encrypted part is JSON holding
the logins and the panel's settings. The settings (such as auto-lock) are inside the
encryption, so nobody can turn auto-lock off by editing a plain file. A file that asks for
very weak or absurdly large Argon2 settings is refused. Every save keeps the previous file
as `passwords.vault.bak`, and writes through a temporary file so a crash can't leave half
a vault.

### Autofill and saving from a page

Servo 0.9 does not tell the browser when a form is submitted, but it can run a script in
a page when the browser asks (`WebView::evaluate_javascript`). So:

- **Fill** runs only when you click it. The browser first checks that the page's
  **origin** (scheme + host name + port, such as `https://example.com`) is *exactly* the
  login's site. The script checks the origin again inside the page, runs only in the
  top-level page (never in frames inside it, which can belong to other sites), and
  finds the visible password box and the text box just before it.
- **Save login from page** reads the visible password box and the box before it, and
  opens the form so you can check before saving.

Exact origin matching is deliberate: a phishing page at `example.com.evil.test` or
`examp1e.com`, or the `http://` version of a site, never gets offered your login. The cost
is that `www.example.com` and `example.com` are different sites: edit the login's site if
a site moves.

### Import and backup

- **Import** reads the `.csv` export of Chrome, Edge, Brave, Opera, Firefox, Safari,
  Bitwarden, 1Password, LastPass, Proton Pass, Dashlane, KeePass and others (columns are
  found by name). Drop the file on the window while the panel is open, or paste its path.
  Logins already saved are skipped. A CSV export is **not** encrypted, so the panel offers
  to delete it afterwards.
- **Make an encrypted backup** copies the vault file to
  `data/passwords-backup-<time>.vault`. It opens with the master password it had when it
  was made. To restore, close the browser and copy it over `data/passwords.vault`.
- There is no plain CSV export on purpose for now (see "Not built yet").

## What it protects you from

- **Someone gets the vault file** (a stolen laptop, a copied backup, a synced folder, a
  thief with your disk): they see random bytes. To read it they must guess your master
  password, and Argon2id makes each guess slow. A long master password makes this
  practically impossible.
- **Someone changes the file**: any change is detected and the vault refuses to open,
  rather than showing altered logins.
- **Phishing look-alike sites**: logins are only offered and filled on the exact origin.
- **Passwords left on the clipboard**: it is emptied after a short time, and on Windows and
  macOS the browser asks the system to keep the password out of clipboard history and
  cloud clipboard.
- **Walking away from the computer**: auto-lock forgets the key and the logins.
- **Leaks through the network or logs**: nothing is sent anywhere, and passwords are never
  written to the console or a log.

## What it does not protect you from

Please read this part: no password manager can do these.

- **Malware on your computer.** A program running as you can log your keystrokes (the
  master password), read the browser's memory while the vault is unlocked, or watch the
  clipboard. Keep the system updated and don't run untrusted programs.
- **A weak master password.** Argon2id slows guessing, it can't stop a short or common
  password from being guessed. Use at least 4 to 5 random words.
- **A forgotten master password.** There is no recovery and no back door, by design.
- **The page you fill a login into.** Once filled, the page's own scripts can read the
  fields, as on every browser. Only fill on sites you trust; the origin check makes sure
  the site is the one you saved.
- **Memory wiping is best effort.** The parts the browser controls are wiped, but copies
  can stay in memory until it is reused: egui keeps its own copies of text being typed
  into boxes, the system clipboard has its own, Servo keeps a copy of a fill script, and
  the operating system can write memory to the page file or hibernation file. This
  matters only to someone who can already read your computer's memory.
- **Losing the file.** If `data/passwords.vault` and its backups are deleted, the logins
  are gone. Make an encrypted backup now and then and keep it somewhere else.

## Not built yet

- An automatic "Save this login?" prompt after you submit a form. Servo 0.9 gives
  embedders no form-submit event. It needs either a form-submission hook in Servo's
  `WebViewDelegate`, or a way for an injected user script to message the browser that
  page scripts can't see or forge (Servo's `UserContentManager` can inject scripts, but
  they run in the page's own world). Until then, use **Save login from page**.
- Filling inside frames (some sites put the login form in an iframe), and
  multi-step logins (username on one page, password on the next) beyond filling what is
  on the current page.
- A key icon inside the address bar or the page's password box.
- Plain CSV export, passkeys, one-time codes (TOTP), sharing, and sync between devices.
- Using the operating system's key store (Windows Hello, macOS Keychain) to unlock.
