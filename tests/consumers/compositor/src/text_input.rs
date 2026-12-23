//! The text fields of the clients. Each client describes its own, and the
//! input method types into the one that has the keyboard.

use smithay::reexports::wayland_protocols::wp::text_input::zv3::server::zwp_text_input_manager_v3::{
    self, ZwpTextInputManagerV3,
};
use smithay::reexports::wayland_protocols::wp::text_input::zv3::server::zwp_text_input_v3::{
    self, ChangeCause, ContentHint, ContentPurpose, ZwpTextInputV3,
};
use smithay::reexports::wayland_server::backend::ClientId;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource, WEnum,
};
use smudge::core::geometry::Rect;
use smudge::embed::InputMethodEdit;

use crate::Compositor;

/// The most bytes of text that a client may tell of its field.
const LONGEST: usize = 4000;

/// What the input method learns of a field.
#[derive(Clone, Default)]
pub struct Field {
    /// The text around the cursor, with the cursor and the other end of the
    /// selection in bytes.
    pub text: Option<(String, u32, u32)>,
    /// What changed the text. Without a word on it, the input method did.
    pub cause: Option<ChangeCause>,
    /// What the text is for. Without a word on it, it is ordinary text.
    pub content: Option<(ContentHint, ContentPurpose)>,
    /// Where the caret is on the surface with the keyboard.
    pub caret: Rect,
}

/// The fields of all clients.
#[derive(Default)]
pub struct TextInputs {
    all: Vec<TextInput>,
    /// The surface whose client may have an active field.
    focus: Option<WlSurface>,
    active: Option<ZwpTextInputV3>,
}

struct TextInput {
    object: ZwpTextInputV3,
    /// How many times the client committed, which it wants to hear back.
    commits: u32,
    field: Field,
    /// What it said since, which counts from its next commit on.
    next: Field,
    enables: Option<bool>,
}

impl TextInputs {
    /// Moves to the client of another surface, or of none. What a client said
    /// before of a field that has not started is void, and it has to enable the
    /// field again. Returns whether an active field ended.
    pub fn set_focus(&mut self, surface: Option<&WlSurface>) -> bool {
        if self.focus.as_ref() == surface {
            return false;
        }
        for one in &mut self.all {
            one.enables = None;
        }
        if let Some(focus) = self.focus.take().filter(Resource::is_alive) {
            let id = focus.id();
            let mut all = self.all.iter().map(|one| &one.object);
            all.by_ref()
                .filter(|object| object.id().same_client_as(&id))
                .for_each(|object| object.leave(&focus));
        }
        if let Some(focus) = surface {
            let all = self.all.iter().map(|one| &one.object);
            all.filter(|object| object.id().same_client_as(&focus.id()))
                .for_each(|object| object.enter(focus));
        }
        self.focus = surface.cloned();
        self.active.take().is_some()
    }

    /// The surface with the active field.
    pub fn surface(&self) -> Option<&WlSurface> {
        self.focus.as_ref().filter(|_| self.active.is_some())
    }

    /// The active field, and how many times its client committed.
    pub fn active(&self) -> Option<(&ZwpTextInputV3, u32, &Field)> {
        let mut all = self.all.iter();
        let one = all.find(|one| Some(&one.object) == self.active.as_ref())?;
        Some((&one.object, one.commits, &one.field))
    }

    /// Hands on what the input method typed, if the field is still active.
    /// The client may have gone on since the `commits` that the input method
    /// knew. The deletion was counted in an old text then and stays out.
    pub fn write(&self, field: &ZwpTextInputV3, commits: u32, edit: InputMethodEdit) {
        let Some((object, newest, _)) = self.active().filter(|one| one.0 == field) else {
            return;
        };
        if !edit.preedit.is_empty() {
            let (begin, end) = edit
                .preedit_cursor
                .map_or((-1, -1), |(begin, end)| (begin as i32, end as i32));
            object.preedit_string(Some(edit.preedit), begin, end);
        }
        if !edit.commit.is_empty() {
            object.commit_string(Some(edit.commit));
        }
        let deletes = (edit.delete_before, edit.delete_after) != (0, 0);
        if deletes && commits == newest {
            object.delete_surrounding_text(edit.delete_before as u32, edit.delete_after as u32);
        }
        object.done(newest);
    }

    /// Whether a client has the keyboard, and with it the say on its fields.
    fn has_focus(&self, object: &ZwpTextInputV3) -> bool {
        let focus = self.focus.as_ref();
        focus.is_some_and(|focus| focus.id().same_client_as(&object.id()))
    }

    /// Ends what the input method composed in the active field.
    pub fn end_composition(&self) {
        if let Some((object, commits, _)) = self.active() {
            object.done(commits);
        }
    }

    /// Takes over what a client said of a field. Returns whether the input
    /// method has to hear of it, and then whether it starts over. A field that
    /// starts while another one is active is ignored.
    fn commit(&mut self, object: &ZwpTextInputV3) -> Option<bool> {
        let has_focus = self.has_focus(object);
        let mut all = self.all.iter_mut();
        let one = all.find(|one| one.object == *object)?;
        one.commits = one.commits.wrapping_add(1);
        let enables = one.enables.take();
        let is_active = self.active.as_ref() == Some(object);
        if !has_focus || !is_active && (enables != Some(true) || self.active.is_some()) {
            return None;
        }
        one.field = one.next.clone();
        one.next.cause = None;
        self.active = (enables != Some(false)).then(|| object.clone());
        Some(enables == Some(true))
    }
}

/// Returns a place in a text that a program named, if there is one.
pub fn place_in(text: &str, at: i32) -> Option<usize> {
    let at = usize::try_from(at).ok();
    at.filter(|at| text.is_char_boundary(*at))
}

impl GlobalDispatch<ZwpTextInputManagerV3, ()> for Compositor {
    fn bind(
        _: &mut Compositor,
        _: &DisplayHandle,
        _: &Client,
        manager: New<ZwpTextInputManagerV3>,
        (): &(),
        init: &mut DataInit<'_, Compositor>,
    ) {
        init.init(manager, ());
    }
}

impl Dispatch<ZwpTextInputManagerV3, ()> for Compositor {
    fn request(
        compositor: &mut Compositor,
        _: &Client,
        _: &ZwpTextInputManagerV3,
        request: zwp_text_input_manager_v3::Request,
        (): &(),
        _: &DisplayHandle,
        init: &mut DataInit<'_, Compositor>,
    ) {
        if let zwp_text_input_manager_v3::Request::GetTextInput { id, .. } = request {
            let object = init.init(id, ());
            let inputs = &mut compositor.input_method.clients;
            if let Some(focus) = inputs.focus.as_ref().filter(|_| inputs.has_focus(&object)) {
                object.enter(focus);
            }
            inputs.all.push(TextInput {
                object,
                commits: 0,
                field: Field::default(),
                next: Field::default(),
                enables: None,
            });
        }
    }
}

/// A client without the keyboard starts no field, so nothing that it says
/// matters until it has one. A value that makes no sense
/// counts as if the client had left it out. The protocol has no error for one, and a newer client can send some that this
/// compositor does not know.
impl Dispatch<ZwpTextInputV3, ()> for Compositor {
    fn request(
        compositor: &mut Compositor,
        _: &Client,
        object: &ZwpTextInputV3,
        request: zwp_text_input_v3::Request,
        (): &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Compositor>,
    ) {
        use zwp_text_input_v3::Request;

        let method = &mut compositor.input_method;
        let mut all = method.clients.all.iter_mut();
        let Some(one) = all.find(|one| one.object == *object) else {
            return;
        };
        match request {
            Request::Commit => {
                if let Some(starts) = method.clients.commit(object) {
                    method.tell(starts);
                    compositor.screen.changed = true;
                }
            }
            Request::Enable => {
                one.enables = Some(true);
                one.next = Field::default();
            }
            Request::Disable => one.enables = Some(false),
            Request::SetSurroundingText {
                text,
                cursor,
                anchor,
            } => {
                let selection = place_in(&text, cursor).zip(place_in(&text, anchor));
                if let Some((cursor, anchor)) = selection.filter(|_| text.len() <= LONGEST) {
                    one.next.text = Some((text, cursor as u32, anchor as u32));
                }
            }
            Request::SetTextChangeCause { cause } => {
                one.next.cause = cause.into_result().ok().or(one.next.cause);
            }
            Request::SetContentType { hint, purpose } => {
                let hint = match hint {
                    WEnum::Value(hint) => hint,
                    WEnum::Unknown(bits) => ContentHint::from_bits_truncate(bits),
                };
                let before = one.next.content.map(|(_, purpose)| purpose);
                let purpose = purpose.into_result().ok().or(before);
                one.next.content = Some((hint, purpose.unwrap_or(ContentPurpose::Normal)));
            }
            Request::SetCursorRectangle {
                x,
                y,
                width,
                height,
            } if width >= 0 && height >= 0 => {
                let [x, y, width, height] = [x, y, width, height].map(|side| side as f32);
                one.next.caret = Rect::new(x, y, x + width, y + height);
            }
            _ => {}
        }
    }

    fn destroyed(compositor: &mut Compositor, _: ClientId, object: &ZwpTextInputV3, (): &()) {
        let method = &mut compositor.input_method;
        method.clients.all.retain(|one| one.object != *object);
        if method.clients.active.as_ref() == Some(object) {
            method.clients.active = None;
            method.tell(false);
            compositor.screen.changed = true;
        }
    }
}
