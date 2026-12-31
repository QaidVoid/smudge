//! What Android wants to know of a node beyond what the adapter says.

#[cfg(target_os = "android")]
use accesskit_android::jni::{Env, errors::Result, objects::JObject, signature::MethodSignature};
use smudge_core::app::App;
use smudge_core::editor::FocusedEditor;
use smudge_core::semantics::{Role, SemanticsNode};
use smudge_core::style::Direction;
use smudge_core::tree::WidgetId;

/// Android's number for the action that copies the selected text.
pub(super) const COPY: i32 = 1 << 14;
/// Its number for the one that pastes.
pub(super) const PASTE: i32 = 1 << 15;
/// Its number for the one that cuts.
pub(super) const CUT: i32 = 1 << 16;
/// Its number for the one that opens something.
pub(super) const EXPAND: i32 = 1 << 18;
/// Its number for the one that closes it again.
pub(super) const COLLAPSE: i32 = 1 << 19;
/// Its number for the one that replaces the whole text.
pub(super) const SET_TEXT: i32 = 1 << 21;

/// Makes the name of a class or a method, with the adapter's own `jni`.
#[cfg(target_os = "android")]
macro_rules! name {
    ($name:literal) => {
        accesskit_android::jni::jni_str!(jni = accesskit_android::jni, $name)
    };
}

/// Makes the signature of a method like `name`.
#[cfg(target_os = "android")]
macro_rules! sig {
    ($signature:literal) => {
        accesskit_android::jni::jni_sig!(jni = accesskit_android::jni, $signature)
    };
}

/// A method that takes a text and returns nothing.
#[cfg(target_os = "android")]
const TEXT: MethodSignature<'static, 'static> = sig!("(Ljava/lang/CharSequence;)V");
/// One that takes a yes or no.
#[cfg(target_os = "android")]
const FLAG: MethodSignature<'static, 'static> = sig!("(Z)V");

/// What the adapter leaves out of a node.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Details {
    /// What a field says while it is empty, and what describes the node.
    pub(super) hint: Option<String>,
    /// Why the app refuses the value of the node, which can be empty.
    pub(super) error: Option<String>,
    pub(super) heading: bool,
    pub(super) link: bool,
    /// The title of a dialog.
    pub(super) pane: Option<String>,
    /// How many rows and columns the node holds, or -1 where nobody knows.
    pub(super) size: Option<[i32; 2]>,
    /// The row and the column of the node in what holds it.
    pub(super) place: Option<[i32; 2]>,
    /// Whether the node names a column.
    pub(super) names_column: bool,
    pub(super) selected: bool,
    /// Whether nothing of the node shows. It is there because it has the focus.
    pub(super) hidden: bool,
    /// How long a person can make the text of the field with the focus.
    pub(super) longest: Option<i32>,
    /// Android's numbers of what a reader can do besides what the adapter
    /// offers.
    pub(super) actions: Vec<i32>,
}

impl Details {
    /// Returns the details of the widget `id`, or `None` when it has no node.
    /// `pastes` says whether the clipboard has text.
    pub(super) fn of(app: &App, id: WidgetId, pastes: bool) -> Option<Details> {
        let node = app.semantics_node(id)?;
        let parent = node.parent.and_then(|parent| app.semantics_node(parent));
        let along = |node: &SemanticsNode| {
            node.role == Role::TabList && app.arrow_axis(node.id) != Some(Direction::Column)
        };
        let row = parent.as_ref().is_some_and(along);
        let line = |count: usize, across: bool, rest| {
            let count = number(count);
            if across { [rest, count] } else { [count, rest] }
        };
        let size = match (node.row_count, node.column_count) {
            (None, None) => node
                .set_size
                .filter(|_| node.role != Role::TreeItem)
                .map(|size| line(size, along(&node), 1)),
            (rows, columns) => Some([rows, columns].map(|count| count.map_or(-1, number))),
        };
        let place = match (node.row_index, node.column_index) {
            (None, None) => node.position.map(|position| line(position, row, 0)),
            (row, column) => Some([row, column].map(|index| index.map_or(0, number))),
        };
        let description = node.description.clone();
        let (error, described) = if node.invalid {
            (Some(description.unwrap_or_default()), None)
        } else {
            (None, description)
        };
        let hints: Vec<_> = [node.placeholder.clone(), described]
            .into_iter()
            .flatten()
            .filter(|hint| !hint.is_empty())
            .collect();
        Some(Details {
            hint: (!hints.is_empty()).then(|| hints.join(", ")),
            error,
            heading: node.role == Role::Heading,
            link: node.role == Role::Link,
            pane: node.label.clone().filter(|_| node.role == Role::Dialog),
            size,
            place,
            names_column: node.role == Role::ColumnHeader,
            selected: node.selected == Some(true),
            hidden: app.visible_bounds(id).is_none(),
            longest: focused(app, id).and_then(|view| view.max_length().map(number)),
            actions: actions(app, &node, pastes),
        })
    }
}

/// Returns the editor of the node `id` while it has the focus.
fn focused(app: &App, id: WidgetId) -> Option<FocusedEditor<'_>> {
    let key = app.editor_key(app.root_surface());
    app.focused_editor(key.filter(|key| key.node == id)?)
}

fn number(count: usize) -> i32 {
    i32::try_from(count).unwrap_or(i32::MAX)
}

fn actions(app: &App, node: &SemanticsNode, pastes: bool) -> Vec<i32> {
    let mut actions = Vec::new();
    if node.disabled {
        return actions;
    }
    match node.expanded {
        Some(true) => actions.push(COLLAPSE),
        Some(false) => actions.push(EXPAND),
        None => {}
    }
    if !app.text_editable(node.id) {
        return actions;
    }
    actions.push(SET_TEXT);
    if let Some(view) = focused(app, node.id) {
        let (anchor, caret) = view.span().selection();
        if anchor != caret && !view.is_sensitive() {
            actions.extend([COPY, CUT]);
        }
        if pastes {
            actions.push(PASTE);
        }
    }
    actions
}

/// Adds `details` to `info`, an `AccessibilityNodeInfo` that the adapter
/// filled.
///
/// # Errors
///
/// Returns the error of a call to Android.
#[cfg(target_os = "android")]
pub(super) fn add(env: &mut Env<'_>, info: &JObject<'_>, details: &Details) -> Result<()> {
    if let Some(hint) = &details.hint {
        let hint = env.new_string(hint)?;
        let method = name!("setHintText");
        env.call_method(info, method, TEXT, &[(&hint).into()])?;
    }
    if let Some(error) = &details.error {
        env.call_method(info, name!("setContentInvalid"), FLAG, &[true.into()])?;
        let error = env.new_string(error)?;
        env.call_method(info, name!("setError"), TEXT, &[(&error).into()])?;
    }
    if details.heading {
        env.call_method(info, name!("setHeading"), FLAG, &[true.into()])?;
    }
    if let Some(title) = &details.pane {
        let title = env.new_string(title)?;
        env.call_method(info, name!("setPaneTitle"), TEXT, &[(&title).into()])?;
    }
    if details.hidden {
        env.call_method(info, name!("setVisibleToUser"), FLAG, &[false.into()])?;
    }
    if let Some(longest) = details.longest {
        let method = name!("setMaxTextLength");
        env.call_method(info, method, sig!("(I)V"), &[longest.into()])?;
    }
    for action in &details.actions {
        let method = name!("addAction");
        env.call_method(info, method, sig!("(I)V"), &[(*action).into()])?;
    }
    if let Some([rows, columns]) = details.size {
        let class = env.find_class(name!(
            "android/view/accessibility/AccessibilityNodeInfo$CollectionInfo"
        ))?;
        let size = env
            .call_static_method(
                &class,
                name!("obtain"),
                sig!("(IIZ)Landroid/view/accessibility/AccessibilityNodeInfo$CollectionInfo;"),
                &[rows.into(), columns.into(), false.into()],
            )?
            .l()?;
        env.call_method(
            info,
            name!("setCollectionInfo"),
            sig!("(Landroid/view/accessibility/AccessibilityNodeInfo$CollectionInfo;)V"),
            &[(&size).into()],
        )?;
    }
    if let Some([row, column]) = details.place {
        let class = env.find_class(name!(
            "android/view/accessibility/AccessibilityNodeInfo$CollectionItemInfo"
        ))?;
        let place = env
            .call_static_method(
                &class,
                name!("obtain"),
                sig!(
                    "(IIIIZZ)Landroid/view/accessibility/AccessibilityNodeInfo$CollectionItemInfo;"
                ),
                &[
                    row.into(),
                    1.into(),
                    column.into(),
                    1.into(),
                    details.names_column.into(),
                    details.selected.into(),
                ],
            )?
            .l()?;
        env.call_method(
            info,
            name!("setCollectionItemInfo"),
            sig!("(Landroid/view/accessibility/AccessibilityNodeInfo$CollectionItemInfo;)V"),
            &[(&place).into()],
        )?;
    }
    if details.link {
        mark_link(env, info)?;
    }
    Ok(())
}

/// Makes the name of `info` a text that is a link as a whole, because Android
/// has no other word for one.
///
/// # Errors
///
/// Returns the error of a call to Android.
#[cfg(target_os = "android")]
pub(super) fn mark_link(env: &mut Env<'_>, info: &JObject<'_>) -> Result<()> {
    let name = env
        .call_method(
            info,
            name!("getContentDescription"),
            sig!("()Ljava/lang/CharSequence;"),
            &[],
        )?
        .l()?;
    if name.is_null() {
        return Ok(());
    }
    let length = env
        .call_method(&name, name!("length"), sig!("()I"), &[])?
        .i()?;
    let class = env.find_class(name!("android/text/SpannableString"))?;
    let text = env.new_object(
        &class,
        sig!("(Ljava/lang/CharSequence;)V"),
        &[(&name).into()],
    )?;
    let nowhere = env.new_string("")?;
    let class = env.find_class(name!("android/text/style/URLSpan"))?;
    let link = env.new_object(&class, sig!("(Ljava/lang/String;)V"), &[(&nowhere).into()])?;
    env.call_method(
        &text,
        name!("setSpan"),
        sig!("(Ljava/lang/Object;III)V"),
        &[(&link).into(), 0.into(), length.into(), 0.into()],
    )?;
    env.call_method(info, name!("setText"), TEXT, &[(&text).into()])?;
    let nothing = JObject::null();
    let method = name!("setContentDescription");
    env.call_method(info, method, TEXT, &[(&nothing).into()])?;
    Ok(())
}
