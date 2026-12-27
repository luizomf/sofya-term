# Settings

There are two, the theme and the font, in `~/.config/sofya/settings.json` (or in `$XDG_CONFIG_HOME`). With
no file, or without one of them, Sofya has its own.

```json
{
  "theme": "~/themes/nord.json",
  "font": { "family": "FiraCode Nerd Font", "size": 13 }
}
```

A theme is a file with 21 colors, and its path starts at home, or in the folder of the settings:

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

The size of the font goes from 4 to 100, and each of the files has at most 64 KB.

Shift Command , reads them again, for the shells that are open too. Sofya never writes in these files. It
says which field is wrong, and goes on without that one.
