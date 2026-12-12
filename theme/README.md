# Theme tokens

`tokens.json` holds every colour, size, gap, corner radius and font size used by the
browser's toolbar and other chrome. Each one has a name (a "token"), so the look can be
changed without touching Rust code.

## Changing the look

1. Start the browser with `cargo run` from the repository folder.
2. Open `theme/tokens.json` in any text editor.
3. Change a value and save. The window updates within about half a second, no restart needed.

If the file has a mistake (a typo in a name, a colour like `"red"` instead of `"#ff0000"`,
a missing comma), the browser keeps the previous look and shows a red message under the
toolbar saying what is wrong and on which line. Fix it, save, and the message goes away.

## What the values mean

- **Colours** are `"#rrggbb"` (like `"#1e90ff"`), or `"#rrggbbaa"` where the last two digits
  are transparency: `00` is invisible, `ff` is solid.
- **Sizes, spacing, rounding and fonts** are in points: pixels at 100% display scaling.
- `"base"` is `"dark"` or `"light"`: the egui look the tokens are laid on top of.

| Section | Token | What it changes |
| --- | --- | --- |
| color | `window_background` | Behind everything, seen before a page has drawn |
| color | `toolbar_background`, `toolbar_border` | Toolbar fill and the line under it |
| color | `panel_background` | Menus, popups, message strips |
| color | `text`, `text_strong`, `text_weak` | Normal, emphasised and dimmed text |
| color | `accent`, `selection`, `hyperlink` | Highlights, selected text, links |
| color | `warning`, `error` | Warning and error text |
| color | `widget_background`, `_hover`, `_active` | Buttons at rest, under the mouse, pressed |
| color | `widget_border`, `widget_border_hover` | Button outlines |
| color | `input_background` | Text fields |
| size | `toolbar_height` | Full toolbar height, padding included |
| size | `border_width` | Lines and outlines |
| size | `widget_min_height`, `icon` | Smallest button height; checkbox size |
| spacing | `item_x`, `item_y` | Gap between neighbouring items |
| spacing | `toolbar_padding_x`, `toolbar_padding_y` | Space inside the toolbar's edges |
| spacing | `button_padding_x`, `button_padding_y` | Space around a button's label |
| spacing | `menu_padding`, `window_padding`, `indent` | Menus, floating windows, indented lists |
| rounding | `toolbar`, `widget`, `menu`, `window` | Corner radius; `0` is square |
| font | `body`, `small`, `button`, `heading`, `monospace` | Text sizes |

You can leave tokens out of the file; missing ones use the built-in value. Names that do not
exist are reported as errors so typos are caught.

## Using a different file

Set the `CUSTOM_BROWSER_TOKENS` environment variable to another file's path. On Windows
PowerShell: `$env:CUSTOM_BROWSER_TOKENS = "C:\path\to\my-theme.json"; cargo run`.

## For developers

The code is in `src/theme/`: `tokens.rs` (names, built-in values, checks), `egui_style.rs`
(tokens to egui style) and `watch.rs` (live reload). When you add or change a token in
`tokens.rs`, regenerate this file with `UPDATE_TOKENS=1 cargo test` (in PowerShell:
`$env:UPDATE_TOKENS = 1; cargo test`); a test fails if the file and the code disagree.
