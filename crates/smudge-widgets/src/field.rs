//! A control with a visible name and a reserved line for validation or help.

use smudge_core::element::{Element, Value};
use smudge_core::geometry::Size;
use smudge_core::paint::PaintOp;
use smudge_core::reactive::{Memo, RwSignal, prelude::*};
use smudge_core::style::{Align, ComputedText, Edges, Overflow, px};
use smudge_core::tree::Dirty;
use smudge_core::widget::{MeasureInput, PaintCx, Panel, Widget, panel};
use smudge_text::{LabelExt, label};

use crate::signal;

/// A column containing a name, a control and a message line.
///
/// Create one with [`field`] and set its messages with [`FieldExt`].
pub struct Field {
    messages: RwSignal<Messages>,
}

impl Widget for Field {
    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        Panel.paint(cx, out);
    }
}

/// The reserved height does not depend on the current message or its width.
struct MessageLine(f32);

impl Widget for MessageLine {
    fn text_changed(&mut self, text: &ComputedText) -> Dirty {
        let height = (text.size * text.line_height).ceil();
        if self.0 == height {
            return Dirty::Paint;
        }
        self.0 = height;
        Dirty::Layout
    }

    fn measure(&mut self, _input: MeasureInput) -> Option<Size> {
        Some(Size {
            width: 0.0,
            height: self.0,
        })
    }

    fn paint(&self, _cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {}
}

#[derive(Default)]
struct Messages {
    error: Option<Value<String>>,
    hint: Option<Value<String>>,
}

#[derive(PartialEq)]
struct Message {
    text: String,
    invalid: bool,
}

impl Messages {
    fn current(&self) -> Message {
        fn read(value: &Option<Value<String>>) -> String {
            match value {
                Some(Value::Static(text)) => text.clone(),
                Some(Value::Dynamic(read)) => read(),
                None => String::new(),
            }
        }

        let error = read(&self.error);
        if error.is_empty() {
            Message {
                text: read(&self.hint),
                invalid: false,
            }
        } else {
            Message {
                text: error,
                invalid: true,
            }
        }
    }
}

/// Creates a field with `name` above `control` and a message below it.
///
/// Its style name is `field`. The headings and messages are `label.name`
/// and `label.message`. A nonempty error adds `.error` to the field, even
/// if the control sets its own invalid state.
///
/// The control keeps its own accessible name, if it has one. Otherwise it
/// takes `name`. The field's message area reserves one line even while empty.
/// Longer messages are truncated visually, but their accessible text is not.
///
/// ```
/// use smudge_core::reactive::RwSignal;
/// use smudge_text::text_input;
/// use smudge_widgets::{FieldExt, field};
///
/// let value = RwSignal::new(String::new());
/// let email = field("Email", text_input(value)).hint("Use a work address");
/// ```
#[track_caller]
pub fn field<W: Widget>(name: impl Into<String>, control: Element<W>) -> Element<Field> {
    let name = name.into();
    let (field, message) = field_state();
    let invalid = message.clone();
    let description = message.clone();
    let text = message.clone();
    field
        .column()
        .style_name("field")
        .default_stylesheet(crate::default_stylesheet())
        .class_if("error", move || message.with(|message| message.invalid))
        .child(label(name.clone()).class("name"))
        .child(
            control
                .default_accessible_label(name)
                .default_invalid(move || invalid.with(|message| message.invalid))
                .default_accessible_description(move || {
                    description.with(|message| message.text.clone())
                }),
        )
        .child(
            panel()
                .align_self(Align::Stretch)
                .shrink(0.0)
                .overflow(Overflow::Clip)
                .child(Element::new(MessageLine(0.0)))
                .child(
                    label(move || text.with(|message| message.text.clone()))
                        .absolute()
                        .inset(Edges::all(px(0.0)))
                        .max_lines(Some(1))
                        .class("message"),
                ),
        )
}

fn field_state() -> (Element<Field>, Memo<Message>) {
    let messages = signal(Messages::default());
    let read = messages.clone();
    (
        Element::new(Field { messages }),
        Memo::new(move || read.with(Messages::current)),
    )
}

/// Configures the message under a [`field`]'s control.
pub trait FieldExt {
    /// Sets the error reason, either fixed or computed from signals.
    ///
    /// A nonempty reason replaces the hint, marks the control invalid and
    /// describes the control to a screen reader. The field leaves any invalid
    /// state or description the control already sets alone, but still shows
    /// the reason in the message line.
    ///
    /// A reactive `reason` callback may read signals and memos but must not
    /// write signals, flush, or clean up owners, even indirectly.
    fn error(self, reason: impl Into<Value<String>>) -> Self;

    /// Sets the help text shown and given as the accessible description while
    /// there is no error. A description set on the control takes precedence.
    ///
    /// A reactive `hint` callback may read signals and memos but must not
    /// write signals, flush, or clean up owners, even indirectly.
    fn hint(self, hint: impl Into<Value<String>>) -> Self;
}

struct Error;
struct Hint;

impl FieldExt for Element<Field> {
    fn error(self, reason: impl Into<Value<String>>) -> Self {
        self.bind(Error, Value::Static(reason.into()), |field, reason| {
            field
                .messages
                .update(|messages| messages.error = Some(reason));
            Dirty::Clean
        })
    }

    fn hint(self, hint: impl Into<Value<String>>) -> Self {
        self.bind(Hint, Value::Static(hint.into()), |field, hint| {
            field.messages.update(|messages| messages.hint = Some(hint));
            Dirty::Clean
        })
    }
}
