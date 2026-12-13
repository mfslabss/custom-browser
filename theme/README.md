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

## Changing the look with the visual editor

1. Click **Theme** in the toolbar (or press Ctrl+Shift+E, Cmd+Shift+E on a Mac). An editor
   panel opens on the right, and the tabs and toolbar stop reacting to clicks.
2. Move the mouse over the tabs or toolbar: the part under it gets a pink outline. Click it.
3. The panel lists the tokens that style that part. Click a colour swatch for a colour
   picker, or type a hex colour next to it. Drag a number sideways, or double-click it and
   type.
4. The change shows straight away and is saved to `tokens.json` a moment later. "Everything"
   at the bottom of the panel lists every token.
5. Click **Done** (or **Theme** again) to go back to browsing.

The editor rewrites `tokens.json` with every token in it. If the file has a mistake, the
editor waits until you fix it, so it never overwrites something you are typing by hand.
Web pages are not editable this way yet; the editor covers the browser's own controls.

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
| color | `input_background` | Text fields, including the address bar |
| color | `address_bar_border`, `address_bar_border_focus` | Address bar outline, and while typing in it |
| color | `tab_strip_background` | The strip behind the tabs |
| color | `tab_background`, `_hover`, `_active` | Other tabs, a tab under the mouse, the selected tab |
| color | `tab_text`, `tab_text_active` | Titles of other tabs, and of the selected tab |
| color | `loading_indicator` | Spinner while a page loads |
| color | `bookmark_star` | The star in the address bar when the page is bookmarked |
| color | `list_row_hover` | A row in the bookmarks or history list under the mouse |
| color | `backdrop_top`, `backdrop_bottom` | The app background: a gradient seen on the new-tab page and behind the tabs |
| color | `backdrop_dim` | Laid over a background picture so text stays readable (the alpha digits set how much) |
| color | `shadow` | Soft shadows under menus, popups, tiles and the selected tab |
| color | `progress` | The filled part of a download's progress bar |
| size | `toolbar_height` | Full toolbar height, padding included |
| size | `border_width` | Lines and outlines |
| size | `widget_min_height`, `icon` | Smallest button height; checkbox and spinner size |
| size | `tab_strip_height` | Height of the row of tabs |
| size | `tab_max_width`, `tab_min_width` | Widest and narrowest a tab can be |
| size | `nav_button` | Back, forward, reload, new-tab and close-tab buttons |
| size | `address_bar_height` | Height of the address bar |
| size | `library_panel_width` | Width of the bookmarks and history panel |
| size | `shadow_blur` | How far soft shadows spread. `0` (the default) turns off all the soft effects: shadows, the address bar's glow and curved tab corners. The Polished plugin pack turns them on |
| size | `downloads_panel_width` | Width of the Downloads panel |
| size | `preview_height` | Tallest a file preview gets in the Downloads panel |
| spacing | `item_x`, `item_y` | Gap between neighbouring items |
| spacing | `toolbar_padding_x`, `toolbar_padding_y` | Space inside the toolbar's edges |
| spacing | `button_padding_x`, `button_padding_y` | Space around a button's label |
| spacing | `menu_padding`, `window_padding`, `indent` | Menus, floating windows, indented lists |
| spacing | `tab_gap`, `tab_padding_x` | Gap between tabs; space inside a tab |
| spacing | `address_bar_padding_x` | Space inside the address bar's edges |
| spacing | `list_row_padding_x`, `list_row_padding_y` | Space inside a bookmarks or history row |
| rounding | `toolbar`, `widget`, `menu`, `window`, `tab`, `address_bar`, `list_row` | Corner radius; `0` is square |
| font | `body`, `small`, `button`, `heading`, `monospace` | Text sizes |
| font | `icon` | Size of the icons on the toolbar buttons |
| backdrop | `chrome_opacity` | How solid the tabs and toolbar are over a background picture: `1` solid, `0` fully see-through |
| backdrop | `blur` | Softens a background picture (`0` to `64`); done once when the picture loads, so it costs nothing while drawing |

## The app background

The **Background** section at the top of the Theme panel picks what is behind the
browser's controls: **Colours only** (the `backdrop_top` to `backdrop_bottom` gradient),
a **Picture** of your own (type its path, or drop the file onto the window while the panel
is open), or the wallpaper you picked in **Wallpaper Engine** or **Lively** (also
available as plugins in the Plugins panel, see `docs/plugins.md`). The choice is saved in
`settings/backdrop.json`, separate from the tokens, so sharing a theme never shares the
path to your pictures.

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
