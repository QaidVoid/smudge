# Markdown

<p class="lead">Show markdown that grows while it is on screen, such as a reply streamed in tokens. Finished blocks retain their text layouts, and the finished document renders as a parse of the whole of it would, short of one <a href="/reference/limits#widgets">limit on reference links</a>.</p>

## Setting it up

Markdown lives behind the `markdown` feature of `smudge`:

```toml
[dependencies]
smudge = { version = "0.7", features = ["markdown"] }
```

That is enough for the first example below. Some later sections need more:

- [Images](#images) and [Math](#math) also need the `image` feature.
- Colors in [highlighted code](#highlighted-code), [your own grammars](#your-own-grammars) and [your own code colors](#your-own-code-colors) need `syntax-highlighting`, which includes `markdown`.

## Showing a document

A `MarkdownSource` holds the document, and `markdown` shows it. Push text into the source as it arrives, and every view of it follows:

```rust
use smudge::markdown::{MarkdownOptions, MarkdownSource, markdown};
use smudge::prelude::*;

let reply = MarkdownSource::new();
let following = RwSignal::new(true);
let view = markdown(
    &reply,
    MarkdownOptions::default()
        .follow_end(following)
        .on_link(|destination| println!("open {destination}")),
)
.height(px(480.0));

reply.push("# Answer\n\nThe build ");
reply.push("**passed**.\n");
```

`follow_end` keeps the view at the end of the document while the signal reads `true`, the way a scroll view's `follow_end` does, so a reply stays in view as it streams. A wheel step up writes `false`, and writing `true` jumps back to the end. `on_link` runs with a link's destination when it is clicked. Links also take the keyboard: Tab and Shift+Tab move through links in mounted paragraphs and footnotes in reading order, Enter activates the focused one, and a focused link does not take selection or copy keys away from the document. Without an `on_link` handler, ordinary links show as text. `clear` empties the source for the next document.

`announce_blocks` has a screen reader speak each block once it completes, so a reply is read as it arrives, a block at a time and never a token at a time. A block completes when the next one starts, so call `finish` on the source when the reply ends, and its last block is spoken too. Leave `announce_blocks` off for a view that shows whole documents, since a document pushed in one piece would be read out whole.

The source divides into top-level blocks: paragraphs, headings, lists, quotes, code blocks, tables and thematic breaks. A block closes once the next one starts, and from then on it keeps its widgets, its text layout and its glyph runs. Prose updates reparse the open block. Eligible fenced code appends use the per-line path described below. A block with reference links is the exception: it parses with the document's link definitions written ahead of it. Opening a block, and a new paragraph, list item or table row in the open block, also renew the document's list of blocks or of selectable text, which takes longer as the document grows. The list mounts only the blocks near the viewport, so a transcript of thousands of blocks stays cheap to scroll. The whole document sits in one [selection scope](./text-and-input#selecting-text), so a drag or the keyboard selects across blocks, and copy takes the text of every block it covers. A code block keeps each line whole and scrolls sideways when a line is wider than the view, while a vertical wheel over it scrolls the document.

A reference link whose definition has not arrived shows its source text, `[like this]`. When a later block brings the definition, only the blocks that cite its label update, and nothing above or below them mounts again.

### Streaming code

An open, unindented fenced code block has an append path: parsing and
selectable-leaf construction process the text a push adds instead of
rebuilding the whole block. Its selection order indexes only new line
keys. Each code line has its own monospace text leaf, so appending to the
last line updates that line and adding a newline mounts the next one.
Selection and copy retain blank lines.

```rust
use smudge::markdown::{MarkdownOptions, MarkdownSource, markdown};
use smudge::prelude::*;

let reply = MarkdownSource::new();
reply.push("```rust\nlet value");
let view = markdown(&reply, MarkdownOptions::default()).height(px(480.0));

reply.push(" = 42;\n");
reply.push("\nprintln!(\"{value}\");\n");
reply.push("```\n");
```

A possible closing fence uses the normal parser path, including when its
characters arrive in separate pushes. Indented or nested fences also use
that path. Appending within one long line still processes that line.

This does not make complete frames independent of block length. The keyed
column, reactive bindings and layout still visit existing lines. The
[current measurements](../internals/performance#streaming-code-headless)
show that a 2,000-line block exceeds the end-to-end two-times target.

## Markdown inside a row

Use `markdown_blocks` for many short documents, such as messages in a
transcript. It renders every block in a plain column at its natural height,
which grows as the source grows. The outer keyed list measures each row
and owns the vertical scroll, including following its end. Pass `transcript`
as the app's build closure, so the list is built inside the app's owner:

```rust
use std::rc::Rc;

use smudge::markdown::{MarkdownOptions, MarkdownSource, markdown_blocks};
use smudge::prelude::*;

let reply = MarkdownSource::new();
reply.push("**Done.** Three tests passed.");
let shown = reply.clone();
let transcript = move || {
    let messages: RwSignal<Rc<[(u64, MarkdownSource)]>> =
        RwSignal::new(Rc::from([(1, shown.clone())]));
    virtual_list_keyed(
        move || messages.get(),
        |(id, _)| *id,
        64.0,
        |(_, source)| markdown_blocks(source, MarkdownOptions::default()),
    )
    .height(px(480.0))
    .follow_end(RwSignal::new(true))
};

reply.push("\n\nThe reply keeps growing.");
```

Selection and copy work across blocks within each message's block view,
but not across separate rows of the outer list. `follow_end` on
`MarkdownOptions` is ignored by `markdown_blocks`. Set it on the outer
list instead. Links, image resolution and block announcements behave as
in `markdown`. Code blocks still have their horizontal scroll view.

Pick `markdown()` for one long document: it scrolls and virtualizes its
blocks. `markdown_blocks` mounts all blocks of each visible message, so
use it for short documents whose rows the outer list virtualizes.

## What renders

Headings, paragraphs, emphasis, strong text, strikethrough (`~~text~~`), inline code, links, bullet and numbered lists, read-only task checkboxes (`- [ ]` and `- [x]`), block quotes, fenced and indented code, thematic breaks, tables and footnotes render. Task checkboxes show their checked state but cannot be toggled. Table columns align left, center or right according to the delimiter row (`:---`, `:---:` or `---:`). Each table column is as wide as its widest cell, up to 40 times the font size, past which its cells wrap. A table narrower than the view keeps that width and does not stretch, and a wider one scrolls sideways. Inline code chips use the existing `SURFACE_HOVER` theme token in both light and dark themes. HTML shows as its source. Images show their descriptions unless you supply an image resolver, and dollar signs are text unless you turn math on. Every line ending, a carriage return or a carriage return and line feed included, reads as a line feed.

```rust
use smudge::markdown::{MarkdownOptions, MarkdownSource, markdown};

let source = MarkdownSource::new();
source.push(
    "- [ ] Review the draft\n\
     - [x] Finish the ~~old~~ `current` version\n\n\
     | Left | Center | Right |\n\
     | :--- | :---: | ---: |\n\
     | Draft | Ready | Done |\n",
);
let view = markdown(&source, MarkdownOptions::default());
```

## Highlighted code

Enable `syntax-highlighting` on `smudge` to color code. It includes
`markdown` and is off by default. Recognized fences use the first word of
the information string as their language. An empty or unknown language
keeps the code plain. `code_view` displays standalone source code even
without highlighting. It scrolls long lines sideways and mounts only the
rows near the viewport. Use `.wrap(true)` to wrap long lines instead.
Selection copies the source text, without the visual wraps or colors. Unwrapped views measure
all lines once to size the horizontal scroll range, then remeasure only
the changed suffix. Use line feeds or carriage-return line-feed pairs to
separate source rows.

```rust
use smudge::markdown::code_view;
use smudge::prelude::px;

let _view = code_view("fn main() { println!(\"hello\"); }\n", "rust")
    .wrap(true)
    .height(px(240.0));
```

It includes grammars for over 200 languages, among them Bash, C, C++, C#,
CSS, diff, Dockerfile, Go, HTML, Java, JavaScript, JSON, Kotlin, Lua,
Makefile, Markdown, PHP, Python, Ruby, Rust, SQL, Swift, TOML, TypeScript
and YAML. A fence names its language by name or file extension, such as
`rust` or `rs`. Support covers common syntax, not every version or embedded
language. Colors are theme tokens:
`CODE_KEYWORD`, `CODE_STRING`, `CODE_COMMENT`, `CODE_FUNCTION`, `CODE_TYPE`
and `CODE_NUMBER`. Changing their values repaints without laying out the
text again. A streaming append continues from cached state. Highlighting
thousands of lines for the first time can take longer than one frame.

### Your own grammars

An app can give the highlighter its own syntax set, to add a language the
bundled collection lacks or to share a set it already loads. Call
`provide_code_syntaxes` while building a view. Fenced code, `code_view` and
`diff_view` built under that owner then use the set, and a language it
lacks stays plain. Views built elsewhere keep the bundled collection, which
stays linked as the fallback. A view reads the set when it is built. The set
is a `SyntaxSet` of the `syntect` crate, version 5.3, which
`smudge::markdown::syntect` re-exports so the versions match. Build it from
grammars that expect a trailing newline on each line, as syntect's
`newlines` sets do.

```rust
use smudge::markdown::syntect::dumps::from_dump_file;
use smudge::markdown::syntect::parsing::SyntaxSet;
use smudge::markdown::{code_view, provide_code_syntaxes};
use smudge::prelude::px;

let build = || {
    if let Ok(syntaxes) = from_dump_file::<SyntaxSet, _>("grammars.packdump") {
        provide_code_syntaxes(syntaxes);
    }
    code_view("fn main() {}\n", "rust").height(px(240.0))
};
```

### Your own code colors

An app can choose how each grammar scope looks, beyond the six code tokens.
A `CodeTheme` is an ordered list of rules. Each rule pairs a scope selector,
such as `entity.name.function` or `comment - comment.block`, with a
`CodeStyle` that may set a color, a weight and an italic face. A field left
`None` is left to the other rules. For each property, the rule whose selector
matches the code most specifically wins, and on a tie the later rule wins.
`CodeTheme::bundled()` is the default look, so extend it to change a part of
it, or start from `CodeTheme::new()`, which shows plain monospace text.
`rule` returns an `InvalidSelector` error for a selector that does not parse.

Call `provide_code_theme` while building a view. Fenced code, `code_view`
and `diff_view` built under that owner then use the theme, and views built
elsewhere keep the bundled one. A color may be a code token, a token the
app defines, or a literal color. A token follows theme switches without
layout, but the app stylesheet must define every token its rules name.
Install the palette shown below with `app.add_stylesheet(palette)`.

```rust
use smudge::markdown::{CodeStyle, CodeTheme, InvalidSelector, code_view, provide_code_theme};
use smudge::prelude::*;

const PARAMETER: ColorToken = ColorToken("code_parameter");

let palette = smudge::core::stylesheet::Stylesheet::new()
    .tokens(|t| { t.color(PARAMETER, Color::rgb(140, 70, 0)); })
    .tokens_for(ColorScheme::Dark, |t| { t.color(PARAMETER, Color::rgb(240, 170, 90)); });

let build = || -> Result<_, InvalidSelector> {
    let theme = CodeTheme::bundled().rule(
        "variable.parameter",
        CodeStyle {
            color: Some(PARAMETER.into()),
            italic: Some(true),
            ..CodeStyle::default()
        },
    )?;
    provide_code_theme(theme);
    Ok(code_view("fn id(n: u32) -> u32 { n }\n", "rust").height(px(240.0)))
};
```

## Editing code

`code_editor(source, language)` edits the source code in a
`RwSignal<String>`. It is a [text area](/guide/text-and-input#text-area)
with line numbers, a background behind the line with the caret and the same
colors as `code_view`. Give it a height, so that a long file lays out and
colors only the lines in sight.

```rust
use smudge::markdown::code_editor;
use smudge::prelude::*;
use smudge::text::CaretRange;

let source = RwSignal::new(String::from("fn main() {\n    run();\n}\n"));
let selection = RwSignal::new(CaretRange::at(0));

let editor = code_editor(source, "rust")
    .indent_width(4)
    .into_area()
    .selection(selection)
    .accessible_label("Source of main.rs")
    .height(px(320.0));
```

`into_area()` returns the text area, which takes a size, the signal of the
selection and everything else a text area takes. Before it, `wrap(true)`
wraps long lines, `line_numbers(false)` leaves the numbers out and
`on_editor_key` handles keys of the app before those of the editor.

| Input | Action |
|---|---|
| Tab, Shift+Tab | Indent the lines that the selection touches, or take one indent or one tab back. |
| Enter | Start a line with the indent of the one above. |
| Home | Go to the first character of the line that is no space, and from there to the start. |
| Escape, then Tab or Shift+Tab | Leave the editor. |
| Press on a line number | Select the line. |

Tab indents, so it does not move the focus as it does elsewhere. A person
who uses the keyboard gets out with Escape followed by Tab. Any other key in
between takes that back. A screen reader says so when it reaches the
editor, with a [text you can translate](/guide/localization#the-texts-of-the-widgets).
Nothing on the screen does, so tell it to people who use the keyboard alone,
for example in a status line. A second Escape reaches the parents, such as a
dialog around the editor. With `indent_width(0)` Tab moves the focus as
usual.

An edit colors the lines below it again only as far as it changes how they
are read. Colors are asked for as far down as the text shows, so a jump to
the end of a file of many thousand lines takes longer than a frame once. A
rule of a [code theme](#your-own-code-colors) can change the color of the
text here, and not its weight or slant.

The numbers are the `text-gutter` of the `code-editor` in a stylesheet, and
the token `--caret-line` is the background of the line with the caret:

```css
code-editor { --caret-line: var(--surface-pressed); }
code-editor > text-gutter { background-color: var(--surface); }
```

Run `cargo run -p smudge --example code_editor --features
syntax-highlighting` for a small one with a status line.

## Diff views

Use `diff_view(old, new)` to compare two source strings, or
`diff_view_from_unified(patch)` to show a unified patch. The second form
returns an error for a malformed hunk. Both show old and new line numbers,
hunk headings, and `+` and `−` marks. The `DIFF_ADDED` and `DIFF_REMOVED`
color tokens set the backgrounds of changed lines. A row that lacks
a final newline is marked `⏎ missing`.

```rust
use smudge::markdown::{diff_view, diff_view_from_unified};
use smudge::prelude::px;

let _comparison = diff_view("let count = 1;\n", "let count = 2;\n")
    .language("rust")
    .height(px(240.0));

let patch = "--- a/main.rs\n+++ b/main.rs\n@@ -1 +1 @@\n-let count = 1;\n+let count = 2;\n";
let _review = diff_view_from_unified(patch)
    .expect("the example contains a complete hunk")
    .wrap(true)
    .height(px(240.0));
```

With `syntax-highlighting`, each file in a patch gets its grammar from the
extension in its headers. The new name decides, and a deletion, whose new name
is `/dev/null`, uses the old one. A timestamp after a tab is not part of the
name. A file whose name has no extension stays monochrome. Set
`.language("rust")` to use one grammar for the whole patch and ignore the
headers. Each hunk starts with fresh syntax state because the patch may omit
preceding lines. Without a recognized grammar or with highlighting disabled,
the text stays monochrome. Highlighting starts when a row mounts. A jump into
a previously unseen hunk also colors the preceding lines of that hunk to
recover its syntax state.

Give the view a bounded height. Only rows near the viewport mount. By
default, long lines scroll sideways in the same viewport, including the
line numbers. Use `.wrap(true)` to reflow long lines instead. A wrapped
line still has one set of line numbers, at its top. To determine the horizontal
scroll extent, the unwrapped view measures all lines before showing them.

## Code block headers

`MarkdownOptions::code_header(true)` shows a header row above each code
block. The row names the language from the fence's info string, its first
word, in the muted text color, and shows nothing there when the fence names
none or the block is indented. A Copy button at the end of the row puts the
block's text on the app's clipboard, without the header and without the
final line feed. The header is off by default, so code blocks look as they
did unless you ask for it.

```rust
use smudge::markdown::{MarkdownOptions, MarkdownSource, markdown};

let source = MarkdownSource::new();
source.push("```rust\nfn main() {\n    println!(\"hello\");\n}\n```\n");
let view = markdown(&source, MarkdownOptions::default().code_header(true));
```

## Link hints

`MarkdownOptions::link_hints(true)` shows a link's destination in a tooltip
below the link's line once the pointer rests on it, with the same delay as
any tooltip, and hides it when the pointer leaves. It is off by default.
Links exist only with an `on_link` handler, so without one no hint shows.
Inline code is set at 0.9 times the size of the text around it either way.

```rust
use smudge::markdown::{MarkdownOptions, MarkdownSource, markdown};

let source = MarkdownSource::new();
source.push("Read [the guide](https://example.com/guide) first.\n");
let options = MarkdownOptions::default()
    .on_link(|destination| println!("open {destination}"))
    .link_hints(true);
let view = markdown(&source, options);
```

## Images

Enable `image` in addition to `markdown` to use the loader. Supply
`MarkdownOptions::images` to resolve images. The destination is passed
unchanged from the parser. Your app decides which locations to load. For
example, this resolver recognizes two asset names:

```rust
use smudge::image::{load_image, load_image_bytes};
use smudge::markdown::{MarkdownOptions, MarkdownSource, markdown};

let source = MarkdownSource::new();
source.push("![Weekly totals](chart)\n\nSales rose ![up](arrow) this week.");
let options = MarkdownOptions::default().images(|destination| match destination {
    "chart" => load_image("assets/totals.png"),
    "arrow" => load_image("assets/arrow.png"),
    _ => load_image_bytes(Vec::new()),
});
let view = markdown(&source, options);
```

An image alone on its paragraph or list item is a picture. When it is
ready, it shows at its natural size and shrinks proportionally to fit its
column. An image inside prose, a heading, a link or a table cell shows in
the line at its natural size, scaled down to the column's width when it is
wider, with its bottom on the baseline, and the line breaks around it. A
press on an image inside a link follows the link. In both cases the
description is the accessible text and the text shown while the image loads
or if the load fails. Selecting across an inline image highlights it, and
copying gives its description. On the web, use a resolver that supplies
encoded bytes instead of file paths.

## Footnotes

A footnote reference, `[^label]`, shows as a superscript number when the
document defines its label with a line such as `[^label]: The note.`. A
reference whose label nothing defines shows its source. Footnotes are
numbered in the order they first show, which for a whole document is the
order they are first referred to. The definitions show at
the end of the document, after a rule, in that order, each with its number
and ending with a `^` link back to its first reference. A press on a
reference brings its definition into view. Pressing `^` brings the first
displayed superscript for that note into view, even in a wide table or beside
a tall inline image. If the paragraph is off screen, the view mounts it and
uses the marker's wrapped line at the current width. If the font box is
taller than the scroll view, the jump uses the height of the digit ink.
A jump can reach a
reference inside another note while paragraphs are still arriving. Once the
marker is visible, scrolling can move it out of view again.

Only the first definition of a label can show. A reference
in its body counts once that definition is reachable from ordinary text,
including through other visible notes. A cycle of notes stays hidden until
a visible reference reaches it.
Selecting and copying the whole document gives the footnotes last, as they
show, even while a code block above them is still streaming.

```rust
use smudge::markdown::{MarkdownOptions, MarkdownSource, markdown};

let source = MarkdownSource::new();
source.push(
    "The build passed[^ci] after the fix[^fix].\n\n\
     [^fix]: The cache key now includes the target.\n\
     [^ci]: Every platform ran.\n",
);
let view = markdown(&source, MarkdownOptions::default());
```

Footnotes work while a reply streams. A definition can arrive after the
references to it, and turns them into links when it does. A footnote keeps
the number it first showed with, so a definition that arrives later for a
reference written earlier takes the next number rather than renumbering
the footnotes already shown.

Each interpretation numbers the references it shows. With math enabled,
`$x[^n]$` is TeX, even when the formula displays its source while an image
is unavailable. A definition for `n` appears only if another reference to
it is visible outside the formula. Its backlink leads to the first such
reference and scrolls its displayed marker into view after layout. A later
focus gesture, handled wheel event, or selection in the same app supersedes
a pending backlink, even before its row mounts. This includes selecting
text in a sibling document. Escape supersedes the jump when it clears a
selection. When two documents request jumps before a frame, the app checks
the mounted views after pending focus moves, scrolls, layout changes and
their handlers settle. A hidden, removed, or exiting view yields to an earlier
eligible jump, as does a document that lost its reference. The app accepts
the jump when the view successfully prepares its destination. The row can
still be offscreen at that point. Hiding the view, losing its owner or
withdrawing its destination after acceptance ends delivery. Mounting the
row again does not repeat a completed jump.
A default view of the same source counts the reference between
the dollar signs. Clearing the source restarts numbering in both views.

## Math

Math is off by default, since a dollar sign in prose is usually money.
`MarkdownOptions::math` turns it on for one view, with a resolver that
renders TeX to an image. Smudge has no TeX renderer of its own, so the app
supplies one. The resolver gets the TeX without its delimiters and a
`MathStyle`: `Inline` for `$...$` and `Display` for `$$...$$`. It returns a
`MathImage`, the image and how far the math extends below its baseline in
logical pixels, or `None` when it cannot render the TeX.

```rust
use smudge::image::load_image;
use smudge::markdown::{MarkdownOptions, MarkdownSource, MathImage, MathStyle, markdown};

let source = MarkdownSource::new();
source.push("A circle of radius $r$ has area\n\n$$\n\\pi r^2\n$$\n");
let options = MarkdownOptions::default().math(|tex, style| {
    let folder = match style {
        MathStyle::Inline => "inline",
        MathStyle::Display => "display",
    };
    Some(MathImage {
        image: load_image(format!("math/{folder}/{}.png", tex.trim())),
        depth: 4.0,
    })
});
let view = markdown(&source, options);
```

Inline math shows in its line, its depth below the baseline, so it lines
up with the text around it. Display math that is all its paragraph holds
shows on its own, centered in the text column. While an image loads, or
when the resolver returns `None` or the image fails, the math shows its
source in the inline code style. Selection, copy and a screen reader read
the source with its delimiters either way. Each paragraph resolves a piece
of math once while it keeps it. Math inside a link follows the link in both
forms, and a label that mixes text and math is one link with one Tab stop.
Math applies to the view whose options
turn it on, so another view of the same source shows the dollar signs as
text.
