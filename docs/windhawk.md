# Windhawk

[Windhawk](https://windhawk.net) is a Windows program that adds small mods to other programs.
A mod is one C++ file. Windhawk compiles it and loads it into the programs you name.

The browser draws all of its own buttons, tabs and menus, so a Windhawk mod cannot restyle
them (use the Theme editor for that). A mod can change the **window frame** around them: title
bar colour, border, rounded corners and the Mica backdrop. The browser itself has no Windhawk
code and no extra crates; it only keeps a stable program name (`custom-browser.exe`) and window
title (`custom-browser`) so mods can find it.

## The frame mod

`windhawk/custom-browser-frame.wh.cpp` follows the theme: once a second it reads
`theme/tokens.json` and paints the title bar and border with the colours you choose by name
(default `tab_strip_background` and `accent`).

1. Install Windhawk.
2. In the browser, open Plugins, find "Windhawk window frame" and press Use. The mod file is
   saved as `plugins/windhawk/windhawk-frame.wh.cpp`. (CLI: `cargo run -- plugin install windhawk-frame`
   then `plugin use windhawk-frame`.)
3. In Windhawk press Create a new mod, paste the file's text, and press Compile.
4. In the mod's settings, set **Theme file** to the full path of `theme/tokens.json`.

Windows 11 is needed for the colours, corners and backdrop. Not tested on real Windows yet.
`catalog/packs/windhawk-frame.plugin.json` holds a copy of the mod; a test keeps it equal to
the file in `windhawk/`.
