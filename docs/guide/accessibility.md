# Accessibility

<p class="lead">On the desktop and on Android, Smudge describes the widget tree to the platform's accessibility API, so screen readers can find, read and operate the interface. Keyboard focus works everywhere.</p>

## What is exposed

Every widget that has a meaning reports a role, and a name or a value:

| Widget | Role | Name |
|---|---|---|
| `button` | Button | Its label text |
| `label`, `rich_text` | Label | Its text, reported as the value and line by line, so a reader can move through it by character, word and line |
| `text_input` | Text input | Its placeholder, with the current text as its value, and line by line with its caret and selection |
| `text_area` | Multi-line text input | Its placeholder, with the current text as its value, and line by line with its caret and selection |
| `scroll` | Scroll view | None by default |
| `virtual_list`, `virtual_list_keyed`, `virtual_list_keyed_revealing` | Scroll view holding a list, with how many rows the list has | None by default. Each mounted row is a list item with its place among all the rows. |
| `virtual_column_keyed` | Scroll view | None by default. The rows report only their own content, with no list around them. |
| The window | Window | The window title |

When an `Element::bind` callback updates a custom widget, Smudge compares its role before and after the write. When it gains a role, its exposed children move under it. When it loses the role, those children return to the nearest exposed ancestor, or to the window if there is none. A focused child keeps focus. An explicit element role keeps the widget exposed in both states. These changes work with paint-only bindings and require no layout pass. At the next incremental reader update, Smudge combines pending repaints and role changes for each widget and checks its parent against the settled tree once.

A link inside a `rich_text` paragraph, and so inside markdown, is a link of its own to a screen reader, named by its text, which the reader can focus and activate. Keyboard focus is reported on the link itself, not on its paragraph. Neighbouring spans that share one handler are one link.

A reader can move the caret and set the selection of a text input or area. Where the desktop adapter sends a whole-value edit, the field applies it as one undo step. Smudge also handles the AccessKit action for replacing just the selection, but its current native desktop adapters do not forward that action. A password field exposes only its mask bullets, not the underlying text, and on Android not even those, because they tell how long it is. The field declines text-editing requests while an input method is composing.

A field's placeholder is its name when it has no other. With an `accessible_label`, or the name of the `field` around it, that is the name and the placeholder is reported as the hint beside it.

A scroll view and the virtual lists report how much further they scroll each way. When a reader asks one to scroll, it moves by a page and keeps the last row or line it showed in sight, and a list builds its rows on the way. Android does that. The current native desktop adapters do not forward that action, so there a reader moves through the mounted rows. `App::scroll` does the same in a headless test, and returns whether the view moved.

A selection made in a [selection scope](./text-and-input#selecting-text) reaches a reader block by block: each label or rich text the selection covers reports the part of its text that is selected. Blocks a virtual list has not mounted report nothing. On Linux a block that does not hold focus may not announce selection changes, though a reader can still ask what is selected.

Smudge also reports bounds, keyboard focus and the press action. A screen reader receives focus changes even when a click changes no pixels. A newly active reader gets a complete tree as soon as the view is ready, even if painting wakes a binding. For later changes in an otherwise idle window, Smudge waits up to two frames for those bindings to settle. Further consecutive wakes count as continuous updates, whether they come from messages, timers or repeated input. Animation, ticks and scripted input count as continuous updates from the start.

During continuous updates, the reader still receives tree changes and announcements. If painting wakes a binding, Smudge checks a new focus again on the next frame. If that frame updates the focused widget, Smudge checks once more. It then reports the target if it has held focus throughout, even if the widget keeps changing. Until then, the reader keeps its previous focus if available, or focuses the window. Leaving a target and returning to it starts a new check.

The projection is on by default through the `a11y` feature of `smudge`, which forwards to `smudge-platform` and reaches the platform accessibility APIs on Windows, macOS, Linux and Android. Building with the feature off drops the projection, and a screen reader finds nothing that Smudge draws. It still finds the [views of Android](/guide/android#android-views-in-a-smudge-app) that an app shows, because Android describes those. It has no effect on the web: see [Known limits](/reference/limits).

## Naming your own elements

A panel you make interactive has no role or name of its own. Give it both:

```rust
use smudge::prelude::*;
use smudge::core::semantics::Role;

let close = panel()
    .size(Size::new(28.0, 28.0))
    .focusable()
    .activate_on_keys()
    .role(Role::Button)
    .accessible_label("Close")
    .on_press(|| println!("closed"));
```

`accessible_label` also accepts a closure, so a name can follow your state:

```rust
let muted = RwSignal::new(false);
let named = muted.clone();

let toggle = panel()
    .role(Role::Button)
    .accessible_label(move || if named.get() { "Unmute" } else { "Mute" }.to_owned());
```

The roles are `Window`, `Group`, `Button`, `Label`, `Image`, `TextInput`, `PasswordInput`, `MultilineTextInput`, `ScrollView`, `List`, `ListItem`, `Splitter`, `CheckBox`, `Switch`, `RadioButton`, `ProgressBar`, `Link`, `Heading`, `MenuBar`, `Menu`, `MenuItem`, `MenuItemCheckBox`, `ComboBox`, `ListBox`, `ListBoxOption`, `Tooltip`, `Slider`, `SpinButton`, `TabList`, `Tab`, `TabPanel`, `Dialog` and `ColorWell`.

A heading reports its level with `accessible_level`, from 1 for the top level down, so a screen reader can move between headings. A heading or a link with no `accessible_label` is named by its text. The markdown view reports its headings this way, and a split's divider reports the share its ratio asks the first pane to take as a value from 0 to 100.

A checkbox or a switch of your own reports whether it is checked, and a progress bar how far it has come. Bind both to the state that draws them:

```rust
use smudge::core::semantics::{Checked, ValueRange};

let on = RwSignal::new(false);
let (read, flip) = (on.clone(), on.clone());
let switch = panel()
    .focusable()
    .activate_on_keys()
    .role(Role::Switch)
    .accessible_label("Wi-Fi")
    .accessible_checked(move || Checked::from(read.get()))
    .on_press(move || flip.update(|on| *on = !*on));

let done = RwSignal::new(0.4);
let progress = panel()
    .role(Role::ProgressBar)
    .accessible_label("Upload")
    .accessible_range(move || ValueRange { value: done.get(), min: 0.0, max: 1.0 });
```

The tabs and the options of a dropdown report their place among the others, and a tab list tells whether it runs across or down, which it takes from `navigate_with_arrows`. A list of your own reports its rows the same way the virtual lists do: give the list `Role::List` and `accessible_set_size(count)`, and each row `Role::ListItem` and `accessible_position(index)`, counted from zero, so a screen reader announces place 39 as "item 40 of 3,000". Both accept a closure, for a count that grows or a row whose place moves.

Four more builders cover what a name and a role leave out. `accessible_value` sets what a control holds, such as the choice a combo box shows, `accessible_description` adds a longer description after the name, as a tooltip's text, `accessible_selected` marks the picked option of a list box, and `accessible_expanded` tells whether what a node opens, such as a menu or a list, is open. Each accepts a closure. The menus, the dropdown and `tooltip_text` set them for you.

A screen reader can also open and close what says that it is open or closed, which presses the node. Where a press does something else, as on a folder that a press picks, `on_expand` hears what the reader asks for, and `App::set_expanded` does the same in a headless test.

In a field that filters a list, the focus stays in the field while the arrows move through the list. Mark the option they act on with `accessible_active`, so a screen reader reads it as if it had the focus. The combobox and the command palette do this for you.

A column header of your own reports its sort with `accessible_sort_direction`, which takes a closure that returns an optional `SortDirection`. It takes precedence over the direction the header's widget reports, so `None` announces the column as unsorted. A header without the builder keeps the direction its widget reports. A sortable `table` sets it for you.

A screen reader toggles a checkbox or a switch by pressing it, so its `on_press` handler is what flips the state, and one without a handler reads as read only. It steps a slider or a spin button by focusing it and pressing Up or Down with no modifiers, whatever keys the user holds, and a held Shift still applies to the next wheel turn. A progress bar without a range reads as busy, with no known progress, and so does one whose range is not finite or runs backwards. `Checked::Mixed` reports a checkbox that is neither checked nor unchecked, such as one over a list whose boxes are partly checked.

A screen reader reads only the visible, reachable part of the window. On the desktop that includes what a scroll view cuts off, and [on Android](./android#screen-readers) it does not. Hiding the entire view leaves the window itself in the accessibility tree. A modal dialog removes the controls behind it from that tree until the dialog closes. These changes are reported without resizing the window.

## Announcing what no widget shows

Some news has no widget to read it from, such as a save that finished. An `Announcer` has a screen reader speak it. Attach it to any element of the view, then announce from anywhere, such as a press handler:

```rust
use smudge::core::semantics::{Announcer, Politeness};

let announcer = Announcer::new();
let saved = announcer.clone();
let save = button("Save")
    .announcer(&announcer)
    .on_press(move || saved.announce("Saved", Politeness::Polite));
```

`Politeness::Polite` waits until the reader finishes what it is saying, and `Politeness::Assertive` cuts in, for news that cannot wait. The app offers messages of one politeness in posting order, including messages from different announcers in the same frame. It keeps the newest 32 eligible messages between reads and drops messages from hidden elements. This does not promise a speech order across urgency levels. The markdown view announces a streamed reply a block at a time with `announce_blocks`, as the [markdown guide](./markdown#showing-a-document) shows.

## Keyboard

- Tab and Shift+Tab move focus through every `focusable()` node in tree order.
- `activate_on_keys()` makes Enter and Space trigger `on_press`, the way the button does.
- The `focused` style patch applies only while focus last moved by keyboard, so a focus ring shows for keyboard users and stays out of the way of mouse users.
- A press on a node takes the focus when the node is focusable and clears it otherwise. `keeps_focus()` makes a press leave the focus where it is, for a toolbar button that acts on the focused field or a scrollbar of your own, so typing goes on where it was.

```rust
let item = panel()
    .focusable()
    .activate_on_keys()
    .border(2.0)
    .border_color(Color::TRANSPARENT)
    .focused(|p| p.border_color(ColorToken::FOCUS_RING));
```

## Testing with a screen reader

Turn on your platform's screen reader, run one of the repository's examples, and move through it with Tab. The screen reader should announce each button and input by name as focus arrives. The Android guide says [what to try with TalkBack](./android#screen-readers).
