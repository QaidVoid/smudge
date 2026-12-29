# Desktop themes

A desktop theme is a UTF-8 text file of style rules. Put one file in your
configuration folder to share its colors and spacing across native Smudge
apps. Start with a copy for just one process.

## Try one file

From the source checkout, try Paper on the gallery:

```sh
SMUDGE_THEME=crates/smudge/examples/themes/paper.css cargo run -p smudge --example gallery
```

Substitute `slate.css` or `high-contrast.css` to try a dark or a high
contrast palette. The [themes example](./themes#try-the-example) loads the
same files as **app** sheets, so it can override your desktop choices.

`SMUDGE_THEME` selects one file instead of the usual locations. Give an
absolute path or a path relative to the working directory at startup.
Set it to the exact word `none` to disable desktop themes for that process.
Unset it or leave it empty to use the usual files. Restart the app after
changing the environment.

## Install a theme

Create missing parent folders and save your rules as `theme.css`.

| Desktop | Your file |
| --- | --- |
| Linux, FreeBSD, OpenBSD, NetBSD and DragonFly BSD | `$XDG_CONFIG_HOME/smudge/theme.css`, normally `$HOME/.config/smudge/theme.css` |
| Windows | `%APPDATA%\smudge\theme.css` |
| macOS | `$HOME/Library/Application Support/smudge/theme.css` |

On Linux and the listed BSDs, each directory in `XDG_CONFIG_DIRS` can
also supply `smudge/theme.css`. The default is `/etc/xdg`. Relative XDG
directories are ignored. For `XDG_CONFIG_DIRS=/a:/b`, Smudge loads `/b`
first, then `/a`, then your file. Later declarations win ties. A missing
file at an ordinary location is fine. A missing explicit file is reported.

Web apps have no desktop file. They can install app sheets and follow
system preferences.

## A complete Paper theme

Copy this into your file. The warm surface and dark type stay the same
even when the app follows a change in system color scheme. The window
background follows the surface. The highlight and pressed colors follow
the accent.

```css
:root {
    --window: var(--surface);
    --surface: #fff9ed;
    --surface-hover: #f5ebd6;
    --surface-pressed: #ebddbd;
    --surface-selected: #f0dfbd;
    --text: #2b2117;
    --text-muted: #62513e;
    --border: #836d55;
    --chart-1: #1f74d8;
    --chart-2: #cf5410;
    --chart-3: #008f75;
    --chart-4: #a87200;
    --chart-5: #d14f86;
    --chart-6: #008a17;
    --chart-7: #6a4ce2;
    --chart-8: #d93a3b;
    --accent: #873c1d;
    --accent-text: contrast-color(var(--accent));
    --accent-hover: color-mix(in oklab, var(--accent), contrast-color(var(--accent-text)) 12%);
    --accent-pressed: color-mix(in oklab, var(--accent), contrast-color(var(--accent-text)) 24%);
    --selection: color-mix(in srgb, var(--accent) 35%, transparent);
    --link: #753a20;
    --focus-ring: #004c8c;
    --error: #982633;
    --error-surface: #fbe6df;
    --success: #27632b;
    --success-surface: #e4efda;
    --info: #14517a;
    --info-surface: #e0ebf3;
    --warning: #754907;
    --warning-surface: #f7eac7;
    --code-comment: #675f50;
    --code-function: #194986;
    --code-keyword: #72265d;
    --code-number: #933119;
    --code-string: #2e5e23;
    --code-type: #15595f;
    --diff-added: #e1f3d7;
    --diff-removed: #fadde0;
    --backdrop: #25180473;
    --radius-small: 2px;
    --scrollbar-width: 8px;
    --radius-medium: 3px;
    --radius-large: 6px;
    --space-small: 4px;
    --space-medium: 8px;
    --space-large: 12px;
}
```

For a palette that switches, put alternate token values inside
`@media (prefers-color-scheme: dark)`. For a small change, keep only
the declarations you want. The rest come from the built-in palette or
other matching rules.

## Import and reload

To share a palette, save it as `palette.css` beside `theme.css` and start
`theme.css` with `@import "palette.css";`. Put all imports **before** other
rules. Imports resolve from the directory of the file containing that
import. If the file is a symbolic link, this is the real file's directory.
Each root has its own 1 MiB allowance including imports. Imports may nest
eight levels. A cycle produces a diagnostic.

Each window loads its rules before the first frame. Save a change to a
file or one of its imports:

- Linux watches for edits, creation, replacement and deletion. It reloads
  after 50 milliseconds without a further change. The watches follow the
  names the theme uses, so an edit made through another hard link of a file
  shows when the window regains focus. The same check covers the files whose
  watch failed or did not fit the directory limit.
- Other native desktops check only when the window regains focus.

The focus check compares modification time and length. An edit that preserves
both goes unnoticed by it.

Each load replaces the previous desktop rules. Deleting a file removes its
rules. If a sheet contains a mistake, valid rules can still apply.
Warnings include the file and position. A load prints up to 20 diagnostics
and summarizes further errors. When available, the
[inspector](./devtools#styles) shows loaded paths and diagnostics.
See [Known limits](/reference/limits) for watching and system preference
support.

## What you can change

Use colors, borders, corner radii, the strokes of marks and spinners, the shapes of
marks, the text of signs, outer shadows, opacity, spacing,
minimum sizes, fonts, text decoration and transitions. You can also set
custom properties. Structural declarations such as `display`, `width`,
positioning and grid placement are diagnosed and dropped, even with
`!important`. To enlarge a part, such as the thumb of a slider, use
`min-width` and `min-height`. See the [property tables](/reference/stylesheets#properties)
and [control names](/reference/style-names).

An app can override the theme. For an accessibility need, mark the
individual declarations that must win, including the foreground when
changing a background. This example makes ordinary button captions easier
to read and keeps a distinct focus border:

```css
button {
    background: black !important;
    border-width: 2px !important;
    border-color: white !important;
}
button > label.caption { color: white !important; }
button:focus-visible { border-color: yellow !important; }
```

Check hovered, pressed, focused and disabled states. Applying important
values to the whole control can erase cues that distinguish them. An
important token wins for that token, not for every property that might
use it. A control using a literal color needs a rule on the property itself.
