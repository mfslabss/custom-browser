# custom-browser

A small web browser built on the [Servo](https://servo.org) engine, with its toolbar drawn
by egui.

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
  search words, and press Enter. Searches go to DuckDuckGo.
- **Back, forward, reload**: the buttons left of the address bar, or Alt+Left, Alt+Right
  and F5 (Cmd+[, Cmd+] and Cmd+R on a Mac). The mouse's side buttons work too.
- **Tabs**: `+` or Ctrl+T opens a tab, click a tab to switch, `×`, a middle click or Ctrl+W
  closes it. Ctrl+Tab and Ctrl+Shift+Tab move between tabs. Links that open in a new
  window open in a new tab.
- **Pages**: click, scroll and type in pages as usual.

## Changing the look

All toolbar colours and sizes are in [`theme/tokens.json`](theme/README.md), and changes
show up while the browser is running.
