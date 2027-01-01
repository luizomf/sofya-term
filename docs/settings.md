# Settings

There are two, the theme and the font, in `~/.config/sofya/settings.json` (or in `$XDG_CONFIG_HOME`):

```json
{
  "theme": "~/themes/nord.json",
  "font": { "family": "FiraCode Nerd Font", "size": 13 }
}
```

Without a font there, Sofya takes FiraCode Nerd Font if you have it, and then Menlo. [Linux](linux.md#fonts) has others. The size goes from 4 to 100.

A theme is a file with 21 colors. This one is what you get without any:

```json
{
  "colors": {
    "background": "#000000", "foreground": "#f0f0ff", "cursor": "#f0f0ff",
    "selectionBackground": "#505064", "selectionForeground": "#f0f0ff",
    "black": "#000000", "red": "#ff80aa", "green": "#00ffbf", "yellow": "#ffd480",
    "blue": "#80aaff", "magenta": "#e2a1f7", "cyan": "#80d4ff", "white": "#f0f0ff",
    "brightBlack": "#505068", "brightRed": "#ff99bb", "brightGreen": "#66ffd9", "brightYellow": "#fee59a",
    "brightBlue": "#99bbff", "brightMagenta": "#ebb4fd", "brightCyan": "#99ddff", "brightWhite": "#ffffff"
  }
}
```

Its path starts at your home, or in the folder of the settings. Each of the two files has at most 64 KB.

`Cmd+,` (`Ctrl+,` on Linux) opens the first of the two in the program that you have for such files, and this page while
there's none. `Shift+Cmd+,` (`Ctrl+Shift+,` on Linux) reads them again, for the shells that are open too. Sofya never
writes in them. If a field is wrong, it says which one and goes on without it.
