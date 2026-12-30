//! What assistive technology asks of the windows, and what the app tells it.

use std::collections::HashMap;
use std::fs;
use std::sync::{Arc, RwLock};

use accesskit_atspi_common::{
    AppContext, CacheNode, CoordType, Error, Event, FullNodeId, Granularity, InterfaceSet,
    NodeIdOrRoot, ObjectEvent, PlatformNode, PlatformRoot, Property, Rect, ScrollType, StateSet,
    WindowEvent,
};

use super::connection::{BUS, Connection};
use super::wire::{CALL, ERROR, Head, In, LONGEST_ARRAY, Message, NO_REPLY, Out, RETURN, SIGNAL};

const ROOT: &str = "/org/a11y/atspi/accessible/root";
const NODES: &str = "/org/a11y/atspi/accessible/";
const NOBODY: &str = "/org/a11y/atspi/null";
const CACHE: &str = "/org/a11y/atspi/cache";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const ACCESSIBLE: &str = "org.a11y.atspi.Accessible";
const REGISTRY: &str = "org.a11y.atspi.Registry";
const ITEM: &str = "((so)(so)(so)iiassusau)";

/// The bit of what the app itself answers of the first interface.
const APP: u32 = 31;

/// The bits of the interfaces that only the app has.
const APPLICATION: u32 = 2;
const CACHE_BIT: u32 = 3;

/// Every interface with its bit, its name, its methods with the types that go in and come
/// out, and its properties.
const TABLE: &[(u32, &str, &str, &str)] = &[
    (
        APP,
        ACCESSIBLE,
        "GetChildAtIndex:i:(so) GetChildren::a(so) GetIndexInParent::i GetRelationSet::a(ua(so)) \
         GetRole::u GetState::au GetApplication::(so) GetInterfaces::as",
        "Name:s Description:s Parent:(so) ChildCount:i Locale:s AccessibleId:s",
    ),
    (
        0,
        ACCESSIBLE,
        "GetChildAtIndex:i:(so) GetChildren::a(so) GetIndexInParent::i GetRelationSet::a(ua(so)) \
         GetRole::u GetLocalizedRoleName::s GetState::au GetAttributes::a{ss} \
         GetApplication::(so) GetInterfaces::as",
        "Name:s Description:s Parent:(so) ChildCount:i Locale:s AccessibleId:s",
    ),
    (
        1,
        "org.a11y.atspi.Action",
        "GetDescription:i:s GetName:i:s GetLocalizedName:i:s GetKeyBinding:i:s \
         GetActions::a(sss) DoAction:i:b",
        "NActions:i",
    ),
    (
        APPLICATION,
        "org.a11y.atspi.Application",
        "",
        "ToolkitName:s Version:s AtspiVersion:s Id:i",
    ),
    (
        CACHE_BIT,
        "org.a11y.atspi.Cache",
        "GetItems::a((so)(so)(so)iiassusau)",
        "",
    ),
    (
        5,
        "org.a11y.atspi.Component",
        "Contains:iiu:b GetAccessibleAtPoint:iiu:(so) GetExtents:u:(iiii) GetLayer::u \
         GrabFocus::b ScrollTo:u:b ScrollToPoint:uii:b",
        "",
    ),
    (
        9,
        "org.a11y.atspi.EditableText",
        "SetTextContents:s:b InsertText:isi:b CopyText:ii: CutText:ii:b DeleteText:ii:b \
         PasteText:i:b",
        "",
    ),
    (
        12,
        "org.a11y.atspi.Image",
        "GetImageExtents:u:(iiii) GetImagePosition:u:ii GetImageSize::ii",
        "ImageDescription:s ImageLocale:s",
    ),
    (
        14,
        "org.a11y.atspi.Selection",
        "GetSelectedChild:i:(so) SelectChild:i:b DeselectSelectedChild:i:b IsChildSelected:i:b \
         SelectAll::b ClearSelection::b DeselectChild:i:b",
        "NSelectedChildren:i",
    ),
    (
        18,
        "org.a11y.atspi.Text",
        "GetStringAtOffset:iu:sii GetText:ii:s SetCaretOffset:i:b GetAttributeValue:is:s \
         GetAttributes:i:a{ss}ii GetDefaultAttributes::a{ss} GetCharacterExtents:iu:iiii \
         GetOffsetAtPoint:iiu:i GetNSelections::i GetSelection:i:ii AddSelection:ii:b \
         RemoveSelection:i:b SetSelection:iii:b GetRangeExtents:iiu:iiii \
         GetAttributeRun:ib:a{ss}ii ScrollSubstringTo:iiu:b ScrollSubstringToPoint:iiuii:b",
        "CharacterCount:i CaretOffset:i",
    ),
    (
        19,
        "org.a11y.atspi.Value",
        "",
        "MinimumValue:d MaximumValue:d MinimumIncrement:d CurrentValue:d",
    ),
];

/// Why a call has no answer.
enum Fault {
    Node(Error),
    Object,
    Interface,
    Member(&'static str),
    Arguments,
    Unsupported,
    Length,
}

impl From<Error> for Fault {
    fn from(error: Error) -> Self {
        Fault::Node(error)
    }
}

impl Fault {
    /// Returns the name of the error, and what it says to a person.
    fn name(&self) -> (&'static str, &'static str) {
        match self {
            Fault::Object | Fault::Node(Error::Defunct | Error::UnsupportedInterface) => {
                ("org.freedesktop.DBus.Error.UnknownObject", "no such object")
            }
            Fault::Node(error) => {
                let text = match error {
                    Error::TooManyChildren => "Too many children.",
                    Error::TooManyCharacters => "Too many characters.",
                    Error::UnsupportedTextGranularity => "Unsupported text granularity.",
                    _ => "Index is too big.",
                };
                ("org.freedesktop.DBus.Error.Failed", text)
            }
            Fault::Interface => (
                "org.freedesktop.DBus.Error.UnknownInterface",
                "no such interface",
            ),
            Fault::Member(name) => (name, "no such member"),
            Fault::Arguments => (
                "org.freedesktop.DBus.Error.InvalidArgs",
                "the arguments do not fit",
            ),
            Fault::Unsupported => (
                "org.freedesktop.DBus.Error.NotSupported",
                "the operation is not supported",
            ),
            Fault::Length => (
                "org.freedesktop.DBus.Error.LimitsExceeded",
                "the answer is too long",
            ),
        }
    }
}

const NO_METHOD: Fault = Fault::Member("org.freedesktop.DBus.Error.UnknownMethod");
const NO_PROPERTY: Fault = Fault::Member("org.freedesktop.DBus.Error.UnknownProperty");

type Done = Result<(), Fault>;

/// The windows of the app on the bus of assistive technology.
pub(super) struct Windows {
    root: PlatformRoot,
    /// Who the registry says is above the app, and the call that asks for it.
    desktop: (String, String),
    embeds: u32,
    embedded: bool,
    nodes: HashMap<(usize, u128), (PlatformNode, InterfaceSet)>,
}

impl Windows {
    /// Shows the windows of `app` on `bus`.
    pub(super) fn new(bus: &mut Connection, app: &Arc<RwLock<AppContext>>) -> Windows {
        bus.follow(&format!(
            "type='signal',sender='{BUS}',member='NameOwnerChanged',arg0='{REGISTRY}'"
        ));
        Windows {
            root: PlatformRoot::new(app),
            desktop: (String::new(), NOBODY.into()),
            embeds: embed(bus),
            embedded: false,
            nodes: HashMap::new(),
        }
    }

    pub(super) fn register(&mut self, node: PlatformNode, more: InterfaceSet) {
        let key = (node.adapter_id(), node.id().into());
        let (_, has) = self
            .nodes
            .entry(key)
            .or_insert((node, InterfaceSet::empty()));
        *has = *has | more;
    }

    pub(super) fn unregister(&mut self, adapter: usize, node: FullNodeId, less: InterfaceSet) {
        let key = (adapter, node.into());
        if let Some((_, has)) = self.nodes.get_mut(&key) {
            *has = *has ^ (*has & less);
            if *has == InterfaceSet::empty() {
                self.nodes.remove(&key);
            }
        }
    }

    pub(super) fn hear(&mut self, bus: &mut Connection, message: &Message<'_>) {
        match message.kind {
            CALL => self.answer(bus, message),
            RETURN if message.answers == self.embeds => {
                let mut body = message.body();
                body.align(8);
                if let (Some(name), Some(path)) = (body.str(), body.str()) {
                    self.desktop = (name.into(), path.into());
                    self.embedded = true;
                }
            }
            SIGNAL if message.member == "NameOwnerChanged" => {
                let mut body = message.body();
                let owner = (body.str(), body.str(), body.str());
                if matches!(owner, (_, _, Some(new)) if !new.is_empty()) {
                    self.embeds = embed(bus);
                }
            }
            _ => {}
        }
    }

    fn answer(&mut self, bus: &mut Connection, call: &Message<'_>) {
        let mut body = Out::default();
        let mut signature = String::new();
        let mut done = self.serve(bus, call, &mut signature, &mut body);
        if body.0.len() > LONGEST_ARRAY {
            done = Err(Fault::Length);
        }
        if call.flags & NO_REPLY != 0 {
            return;
        }
        let mut head = Head {
            kind: RETURN,
            answers: call.serial,
            to: call.sender,
            signature: &signature,
            ..Head::default()
        };
        if let Err(fault) = done {
            let (name, text) = fault.name();
            body = Out::default();
            body.str(text);
            head.kind = ERROR;
            head.error = name;
            head.signature = "s";
        }
        bus.send(head, &body);
    }

    fn serve(
        &mut self,
        bus: &mut Connection,
        call: &Message<'_>,
        signature: &mut String,
        out: &mut Out,
    ) -> Done {
        let node = match call.path {
            ROOT | CACHE | "/" => None,
            path => {
                let id = path.strip_prefix(NODES).and_then(|id| id.split_once('/'));
                let id =
                    id.and_then(|(adapter, id)| Some((adapter.parse().ok()?, id.parse().ok()?)));
                Some(
                    id.and_then(|id| self.nodes.get(&id))
                        .ok_or(Fault::Object)?
                        .clone(),
                )
            }
        };
        let has = match (&node, call.path) {
            (Some((_, has)), _) => has.bits(),
            (None, ROOT) if self.embedded => 1 << APP | 1 << APPLICATION,
            (None, ROOT) => 1 << APPLICATION,
            (None, CACHE) if self.embedded => 1 << CACHE_BIT,
            _ => 0,
        };
        let node = node.map(|(node, _)| node);
        let find = |name: &str| {
            let found = TABLE
                .iter()
                .find(|row| row.1 == name && has & 1 << row.0 != 0);
            found.ok_or(Fault::Interface)
        };
        let mut body = call.body();
        match call.interface {
            PROPERTIES => {
                let name = body.str().ok_or(Fault::Arguments)?;
                let (_, interface, _, properties) = find(name)?;
                let mut all = properties
                    .split_whitespace()
                    .filter_map(|one| one.split_once(':'));
                match (call.member, call.signature) {
                    ("Get", "ss") => {
                        let wanted = body.str().ok_or(Fault::Arguments)?;
                        let (name, kind) =
                            all.find(|(name, _)| *name == wanted).ok_or(NO_PROPERTY)?;
                        signature.push('v');
                        out.signature(kind);
                        self.property(&bus.name, node.as_ref(), name, out)
                    }
                    ("GetAll", "s") => {
                        signature.push_str("a{sv}");
                        out.array(8, |out| {
                            for (name, kind) in all {
                                let start = out.0.len();
                                out.align(8);
                                out.str(name);
                                out.signature(kind);
                                if self.property(&bus.name, node.as_ref(), name, out).is_err() {
                                    out.0.truncate(start);
                                }
                            }
                        });
                        Ok(())
                    }
                    ("Set", "ssv") => {
                        let name = body.str().ok_or(Fault::Arguments)?;
                        let kind = body.signature().ok_or(Fault::Arguments)?;
                        let mut news = Out::default();
                        news.str(interface);
                        match (name, kind, &node) {
                            ("Id", "i", None) => {
                                let id = body.i32().ok_or(Fault::Arguments)?;
                                self.root.set_id(id)?;
                            }
                            ("CurrentValue", "d", Some(node)) => {
                                node.set_current_value(body.f64().ok_or(Fault::Arguments)?)?;
                            }
                            _ => return Err(NO_PROPERTY),
                        }
                        let mut now = Ok(());
                        news.array(8, |news| {
                            news.str(name);
                            news.signature(kind);
                            now = self.property(&bus.name, node.as_ref(), name, news);
                        });
                        news.array(4, |_| {});
                        if now.is_ok() {
                            signal(
                                bus,
                                call.path,
                                PROPERTIES,
                                "PropertiesChanged",
                                "sa{sv}as",
                                &news,
                            );
                        }
                        Ok(())
                    }
                    _ => Err(NO_METHOD),
                }
            }
            "org.freedesktop.DBus.Peer" if call.member == "Ping" => Ok(()),
            "org.freedesktop.DBus.Peer" if call.member == "GetMachineId" => {
                let places = ["/etc/machine-id", "/var/lib/dbus/machine-id"];
                let mut found = places
                    .iter()
                    .filter_map(|place| fs::read_to_string(place).ok());
                signature.push('s');
                out.str(found.next().ok_or(Fault::Unsupported)?.trim());
                Ok(())
            }
            "org.freedesktop.DBus.Introspectable" if call.member == "Introspect" => {
                signature.push('s');
                out.str(&introspect(has));
                Ok(())
            }
            name => {
                let (_, interface, methods, _) = find(name)?;
                let mut methods = methods.split_whitespace();
                let kinds = methods.find_map(|method| {
                    method
                        .strip_prefix(call.member)?
                        .strip_prefix(':')?
                        .split_once(':')
                });
                let (takes, gives) = kinds.ok_or(NO_METHOD)?;
                if takes != call.signature {
                    return Err(Fault::Arguments);
                }
                signature.push_str(gives);
                match node {
                    Some(node) => {
                        let asked = Asked {
                            node: &node,
                            name: &bus.name,
                        };
                        asked.call(interface, call.member, body, out)
                    }
                    None => self.root_call(&bus.name, call.member, body, out),
                }
            }
        }
    }

    fn property(&self, me: &str, node: Option<&PlatformNode>, name: &str, out: &mut Out) -> Done {
        let Some(node) = node else {
            return self.root_property(name, out);
        };
        match name {
            "Name" => out.str(&node.name()?),
            "Description" => out.str(&node.description()?),
            "Parent" => target(out, me, node.adapter_id(), &node.parent()?),
            "ChildCount" => out.i32(node.child_count()?),
            "Locale" => out.str(""),
            "AccessibleId" => out.str(&node.accessible_id()?),
            "NActions" => out.i32(node.n_actions()?),
            "ImageDescription" => out.str(&node.description()?),
            "NSelectedChildren" => out.i32(node.n_selected_children()?),
            "CharacterCount" => out.i32(node.character_count()?),
            "CaretOffset" => out.i32(node.caret_offset()?),
            "MinimumValue" => out.f64(node.minimum_value()?),
            "MaximumValue" => out.f64(node.maximum_value()?),
            "MinimumIncrement" => out.f64(node.minimum_increment()?),
            "CurrentValue" => out.f64(node.current_value()?),
            _ => return Err(Fault::Unsupported),
        }
        Ok(())
    }

    fn root_property(&self, name: &str, out: &mut Out) -> Done {
        let root = &self.root;
        match name {
            "Name" => out.str(&root.name()?),
            "Description" => out.str(&root.description()?),
            "Parent" => address(out, &self.desktop.0, &self.desktop.1),
            "ChildCount" => out.i32(root.child_count()?),
            "Locale" | "AccessibleId" => out.str(""),
            "ToolkitName" => out.str(&root.toolkit_name()?),
            "Version" => out.str(&root.toolkit_version()?),
            "AtspiVersion" => out.str("2.1"),
            "Id" => out.i32(root.id()?),
            _ => return Err(NO_PROPERTY),
        }
        Ok(())
    }

    fn root_call(&self, me: &str, member: &str, mut body: In<'_>, out: &mut Out) -> Done {
        let root = &self.root;
        match member {
            "GetItems" => {
                let items = root.map_descendant_cache_nodes(|node| node);
                let items: Vec<CacheNode> = items?;
                let (name, about) = (root.name()?, root.description()?);
                let count = root.child_count()?;
                out.array(8, |out| {
                    out.align(8);
                    for path in [ROOT, ROOT] {
                        address(out, me, path);
                    }
                    address(out, &self.desktop.0, &self.desktop.1);
                    out.i32(root.index_in_parent());
                    out.i32(count);
                    interfaces(out, root.interfaces());
                    out.str(&name);
                    out.u32(root.role() as u32);
                    out.str(&about);
                    states(out, root.state());
                    for node in &items {
                        item(out, me, node);
                    }
                });
            }
            "GetChildAtIndex" => {
                let index = place(&mut body)?;
                match root.child_id_at_index(index)? {
                    Some((adapter, id)) => address(out, me, &path(adapter, id)),
                    None => address(out, "", NOBODY),
                }
            }
            "GetChildren" => {
                let children: Vec<_> = root.map_child_ids(|child| child)?;
                out.array(8, |out| {
                    for (adapter, id) in children {
                        address(out, me, &path(adapter, id));
                    }
                });
            }
            "GetIndexInParent" => out.i32(root.index_in_parent()),
            "GetRelationSet" => out.array(8, |_| {}),
            "GetRole" => out.u32(root.role() as u32),
            "GetState" => states(out, root.state()),
            "GetApplication" => address(out, me, ROOT),
            "GetInterfaces" => interfaces(out, root.interfaces()),
            _ => return Err(NO_METHOD),
        }
        Ok(())
    }

    /// Tells of a node that came.
    pub(super) fn tell_added(bus: &mut Connection, node: &PlatformNode) {
        if let Ok(node) = node.cache_node() {
            let mut body = Out::default();
            item(&mut body, &bus.name, &node);
            signal(
                bus,
                CACHE,
                "org.a11y.atspi.Cache",
                "AddAccessible",
                ITEM,
                &body,
            );
        }
    }

    /// Tells of a node that went.
    pub(super) fn tell_removed(bus: &mut Connection, adapter: usize, node: FullNodeId) {
        let mut body = Out::default();
        address(&mut body, &bus.name, &path(adapter, node));
        signal(
            bus,
            CACHE,
            "org.a11y.atspi.Cache",
            "RemoveAccessible",
            "(so)",
            &body,
        );
    }
}

/// Tells the registry of the app, and returns the number of that call.
fn embed(bus: &mut Connection) -> u32 {
    let mut body = Out::default();
    address(&mut body, &bus.name, ROOT);
    let head = Head {
        kind: CALL,
        path: ROOT,
        interface: "org.a11y.atspi.Socket",
        member: "Embed",
        to: REGISTRY,
        signature: "(so)",
        ..Head::default()
    };
    bus.send(head, &body)
}

/// What an event carries beside its two numbers.
enum Detail {
    Nothing,
    Text(String),
    Object(NodeIdOrRoot),
    Bounds(Rect),
    Role(u32),
    Number(f64),
}

/// Tells what happened in the window `adapter`.
pub(super) fn tell(bus: &mut Connection, adapter: usize, event: Event) {
    let (at, interface, member, kind, numbers, detail) = match event {
        Event::Cache(_) | Event::Document { .. } => return,
        Event::Window {
            target,
            name,
            event,
        } => {
            let member = match event {
                WindowEvent::Activated => "Activate",
                WindowEvent::Deactivated => "Deactivate",
            };
            let interface = "org.a11y.atspi.Event.Window";
            let at = NodeIdOrRoot::Node(target);
            (at, interface, member, "", (0, 0), Detail::Text(name))
        }
        Event::Object { target, event } => {
            let (member, kind, numbers, detail) = describe(event);
            let interface = "org.a11y.atspi.Event.Object";
            (target, interface, member, kind, numbers, detail)
        }
    };
    let mut body = Out::default();
    body.str(kind);
    pair(&mut body, numbers);
    match detail {
        Detail::Nothing => {
            body.signature("u");
            body.u32(0);
        }
        Detail::Text(text) => {
            body.signature("s");
            body.str(&text);
        }
        Detail::Object(to) => {
            body.signature("(so)");
            target(&mut body, &bus.name, adapter, &to);
        }
        Detail::Bounds(bounds) => {
            body.signature("(iiii)");
            body.align(8);
            rect(&mut body, bounds);
        }
        Detail::Role(role) => {
            body.signature("u");
            body.u32(role);
        }
        Detail::Number(number) => {
            body.signature("d");
            body.f64(number);
        }
    }
    body.array(8, |_| {});
    let at = match at {
        NodeIdOrRoot::Root => ROOT.to_owned(),
        NodeIdOrRoot::Node(id) => path(adapter, id),
    };
    signal(bus, &at, interface, member, "siiva{sv}", &body);
}

/// Returns the member that tells of `event`, with what it carries.
fn describe(event: ObjectEvent) -> (&'static str, &'static str, (i32, i32), Detail) {
    let node = |id| Detail::Object(NodeIdOrRoot::Node(id));
    match event {
        ObjectEvent::ActiveDescendantChanged(child) => {
            ("ActiveDescendantChanged", "", (0, 0), node(child))
        }
        ObjectEvent::Announcement(message, politeness) => (
            "Announcement",
            "",
            (politeness as i32, 0),
            Detail::Text(message),
        ),
        ObjectEvent::BoundsChanged(bounds) => ("BoundsChanged", "", (0, 0), Detail::Bounds(bounds)),
        ObjectEvent::CaretMoved(offset) => ("TextCaretMoved", "", (offset, 0), Detail::Nothing),
        ObjectEvent::ChildAdded(index, child) => {
            let index = i32::try_from(index).unwrap_or(i32::MAX);
            ("ChildrenChanged", "add", (index, 0), node(child))
        }
        ObjectEvent::ChildRemoved(child) => ("ChildrenChanged", "remove", (-1, 0), node(child)),
        ObjectEvent::PropertyChanged(property) => {
            let (kind, detail) = match property {
                Property::Name(name) => ("accessible-name", Detail::Text(name)),
                Property::Description(about) => ("accessible-description", Detail::Text(about)),
                Property::Parent(parent) => ("accessible-parent", Detail::Object(parent)),
                Property::Role(role) => ("accessible-role", Detail::Role(role as u32)),
                Property::Value(value) => ("accessible-value", Detail::Number(value)),
            };
            ("PropertyChange", kind, (0, 0), detail)
        }
        ObjectEvent::SelectionChanged => ("SelectionChanged", "", (0, 0), Detail::Nothing),
        ObjectEvent::StateChanged(state, on) => {
            let name = state.to_static_str();
            ("StateChanged", name, (on.into(), 0), Detail::Nothing)
        }
        ObjectEvent::TextInserted {
            start_index,
            length,
            content,
        } => (
            "TextChanged",
            "insert",
            (start_index, length),
            Detail::Text(content),
        ),
        ObjectEvent::TextRemoved {
            start_index,
            length,
            content,
        } => (
            "TextChanged",
            "delete",
            (start_index, length),
            Detail::Text(content),
        ),
        ObjectEvent::TextSelectionChanged => ("TextSelectionChanged", "", (0, 0), Detail::Nothing),
    }
}

/// Broadcasts `body`, unless it is longer than any message.
fn signal(
    bus: &mut Connection,
    path: &str,
    interface: &str,
    member: &str,
    signature: &str,
    body: &Out,
) {
    if body.0.len() <= LONGEST_ARRAY {
        let head = Head {
            kind: SIGNAL,
            path,
            interface,
            member,
            signature,
            ..Head::default()
        };
        bus.send(head, body);
    }
}

fn path(adapter: usize, node: FullNodeId) -> String {
    format!("{NODES}{adapter}/{}", u128::from(node))
}

fn address(out: &mut Out, name: &str, path: &str) {
    out.align(8);
    out.str(name);
    out.str(path);
}

fn target(out: &mut Out, name: &str, adapter: usize, to: &NodeIdOrRoot) {
    match to {
        NodeIdOrRoot::Root => address(out, name, ROOT),
        NodeIdOrRoot::Node(id) => address(out, name, &path(adapter, *id)),
    }
}

fn rect(
    out: &mut Out,
    Rect {
        x,
        y,
        width,
        height,
    }: Rect,
) {
    for side in [x, y, width, height] {
        out.i32(side);
    }
}

fn interfaces(out: &mut Out, all: InterfaceSet) {
    out.array(4, |out| {
        for (bit, name, ..) in TABLE {
            if all.bits() & 1 << bit != 0 {
                out.str(name);
            }
        }
    });
}

fn states(out: &mut Out, all: StateSet) {
    let bits = all.bits();
    out.array(4, |out| {
        out.u32(bits as u32);
        out.u32((bits >> 32) as u32);
    });
}

fn attributes(out: &mut Out, all: HashMap<&'static str, String>) {
    out.array(8, |out| {
        for (key, value) in all {
            out.align(8);
            out.str(key);
            out.str(&value);
        }
    });
}

fn item(out: &mut Out, me: &str, node: &CacheNode) {
    out.align(8);
    address(out, me, &path(node.adapter_id, node.id));
    address(out, me, ROOT);
    target(out, me, node.adapter_id, &node.parent);
    out.i32(node.index_in_parent);
    out.i32(node.child_count);
    interfaces(out, node.interfaces);
    out.str(&node.name);
    out.u32(node.role as u32);
    out.str(&node.description);
    states(out, node.states);
}

/// Reads an index, which cannot be negative.
fn place(body: &mut In<'_>) -> Result<usize, Fault> {
    let index = body.i32().ok_or(Fault::Arguments)?;
    index.try_into().map_err(|_| Fault::Arguments)
}

fn space(body: &mut In<'_>) -> Result<CoordType, Fault> {
    Ok(match body.u32() {
        Some(0) => CoordType::Screen,
        Some(1) => CoordType::Window,
        Some(2) => CoordType::Parent,
        _ => return Err(Fault::Arguments),
    })
}

fn scroll(body: &mut In<'_>) -> Result<ScrollType, Fault> {
    use ScrollType::{Anywhere, BottomEdge, BottomRight, LeftEdge, RightEdge, TopEdge, TopLeft};
    let all = [
        TopLeft,
        BottomRight,
        TopEdge,
        BottomEdge,
        LeftEdge,
        RightEdge,
        Anywhere,
    ];
    let index = body.u32().ok_or(Fault::Arguments)?;
    all.get(index as usize).copied().ok_or(Fault::Arguments)
}

/// A node that was asked for something.
struct Asked<'a> {
    node: &'a PlatformNode,
    name: &'a str,
}

impl Asked<'_> {
    fn object(&self, out: &mut Out, id: Option<FullNodeId>) {
        match id {
            Some(id) => address(out, self.name, &path(self.node.adapter_id(), id)),
            None => address(out, "", NOBODY),
        }
    }

    fn call(&self, interface: &str, member: &str, mut body: In<'_>, out: &mut Out) -> Done {
        let node = self.node;
        let body = &mut body;
        let number = |body: &mut In<'_>| body.i32().ok_or(Fault::Arguments);
        let text = interface.ends_with("Text");
        match member {
            "GetChildAtIndex" => self.object(out, node.child_at_index(place(body)?)?),
            "GetChildren" => {
                let children: Vec<_> = node.map_children(|id| id)?;
                out.array(8, |out| {
                    for id in children {
                        self.object(out, Some(id));
                    }
                });
            }
            "GetIndexInParent" => out.i32(node.index_in_parent()?),
            "GetRelationSet" => {
                let set = node.relation_set(|id| id)?;
                out.array(8, |out| {
                    for (kind, targets) in set {
                        out.align(8);
                        out.u32(kind as u32);
                        out.array(8, |out| {
                            for id in targets {
                                self.object(out, Some(id));
                            }
                        });
                    }
                });
            }
            "GetRole" => out.u32(node.role()? as u32),
            "GetLocalizedRoleName" => out.str(&node.localized_role_name()?),
            "GetState" => states(out, node.state()),
            "GetAttributes" if text => {
                let (all, start, end) = node.text_attributes(number(body)?)?;
                attributes(out, all);
                pair(out, (start, end));
            }
            "GetAttributes" => attributes(out, node.attributes()?),
            "GetApplication" => address(out, self.name, ROOT),
            "GetInterfaces" => interfaces(out, node.interfaces()?),
            "GetDescription" | "GetKeyBinding" => out.str(""),
            "GetName" | "GetLocalizedName" => out.str(&node.action_name(number(body)?)?),
            "GetActions" => {
                let actions = node.actions()?;
                out.array(8, |out| {
                    for action in actions {
                        out.align(8);
                        out.str(&action.localized_name);
                        out.str(&action.description);
                        out.str(&action.key_binding);
                    }
                });
            }
            "DoAction" => out.bool(node.do_action(number(body)?)?),
            "Contains" => {
                let (x, y) = (number(body)?, number(body)?);
                out.bool(node.contains(x, y, space(body)?)?);
            }
            "GetAccessibleAtPoint" => {
                let (x, y) = (number(body)?, number(body)?);
                self.object(out, node.accessible_at_point(x, y, space(body)?)?);
            }
            "GetExtents" => rect(out, node.extents(space(body)?)?),
            "GetLayer" => out.u32(node.layer()? as u32),
            "GrabFocus" => out.bool(node.grab_focus()?),
            "ScrollTo" => out.bool(node.scroll_to(scroll(body)?)?),
            "ScrollToPoint" => {
                let space = space(body)?;
                out.bool(node.scroll_to_point(space, number(body)?, number(body)?)?);
            }
            "GetAttributeValue" => {
                let offset = number(body)?;
                let name = body.str().ok_or(Fault::Arguments)?;
                out.str(&node.text_attribute_value(offset, name)?);
            }
            "GetDefaultAttributes" => attributes(out, node.default_text_attributes()?),
            "SetTextContents" => {
                let contents = body.str().ok_or(Fault::Arguments)?;
                out.bool(node.set_text_contents(contents)?);
            }
            "GetImageExtents" => rect(out, node.extents(space(body)?)?),
            "GetImagePosition" => pair(out, node.image_position(space(body)?)?),
            "GetImageSize" => pair(out, node.image_size()?),
            "GetSelectedChild" => self.object(out, node.selected_child(place(body)?)?),
            "SelectChild" => out.bool(node.select_child(place(body)?)?),
            "DeselectSelectedChild" => out.bool(node.deselect_selected_child(place(body)?)?),
            "IsChildSelected" => out.bool(node.is_child_selected(place(body)?)?),
            "SelectAll" => out.bool(node.select_all()?),
            "ClearSelection" => out.bool(node.clear_selection()?),
            "DeselectChild" => out.bool(node.deselect_child(place(body)?)?),
            "GetStringAtOffset" => {
                let offset = number(body)?;
                let unit = match body.u32() {
                    Some(0) => Granularity::Char,
                    Some(1) => Granularity::Word,
                    Some(2) => Granularity::Sentence,
                    Some(3) => Granularity::Line,
                    Some(4) => Granularity::Paragraph,
                    _ => return Err(Fault::Arguments),
                };
                let (string, start, end) = node.string_at_offset(offset, unit)?;
                out.str(&string);
                pair(out, (start, end));
            }
            "GetText" => out.str(&node.text(number(body)?, number(body)?)?),
            "SetCaretOffset" => out.bool(node.set_caret_offset(number(body)?)?),
            "GetCharacterExtents" => {
                let offset = number(body)?;
                rect(out, node.character_extents(offset, space(body)?)?);
            }
            "GetOffsetAtPoint" => {
                let (x, y) = (number(body)?, number(body)?);
                out.i32(node.offset_at_point(x, y, space(body)?)?);
            }
            "GetNSelections" => out.i32(node.n_selections()?),
            "GetSelection" => pair(out, node.selection(number(body)?)?),
            "AddSelection" => out.bool(node.add_selection(number(body)?, number(body)?)?),
            "RemoveSelection" => out.bool(node.remove_selection(number(body)?)?),
            "SetSelection" => {
                let index = number(body)?;
                out.bool(node.set_selection(index, number(body)?, number(body)?)?);
            }
            "GetRangeExtents" => {
                let (start, end) = (number(body)?, number(body)?);
                rect(out, node.range_extents(start, end, space(body)?)?);
            }
            "GetAttributeRun" => {
                let offset = number(body)?;
                let defaults = body.u32().ok_or(Fault::Arguments)? == 1;
                let (all, start, end) = node.text_attribute_run(offset, defaults)?;
                attributes(out, all);
                pair(out, (start, end));
            }
            "ScrollSubstringTo" => {
                let (start, end) = (number(body)?, number(body)?);
                out.bool(node.scroll_substring_to(start, end, scroll(body)?)?);
            }
            "ScrollSubstringToPoint" => {
                let (start, end) = (number(body)?, number(body)?);
                let space = space(body)?;
                let (x, y) = (number(body)?, number(body)?);
                out.bool(node.scroll_substring_to_point(start, end, space, x, y)?);
            }
            _ => return Err(Fault::Unsupported),
        }
        Ok(())
    }
}

fn pair(out: &mut Out, (first, second): (i32, i32)) {
    out.i32(first);
    out.i32(second);
}

/// Describes the interfaces of the bits in `has`.
fn introspect(has: u32) -> String {
    let mut text = String::from("<node>\n");
    let standard = [
        ("org.freedesktop.DBus.Peer", "Ping:: GetMachineId::s", ""),
        ("org.freedesktop.DBus.Introspectable", "Introspect::s", ""),
        (PROPERTIES, "Get:ss:v GetAll:s:a{sv} Set:ssv:", ""),
    ];
    let own = TABLE.iter().filter(|row| has & 1 << row.0 != 0);
    let all = standard
        .into_iter()
        .chain(own.map(|row| (row.1, row.2, row.3)));
    for (interface, methods, properties) in all {
        text += &format!("<interface name=\"{interface}\">\n");
        for method in methods.split_whitespace() {
            let mut parts = method.split(':');
            let mut part = || parts.next().unwrap_or_default();
            let (name, takes, gives) = (part(), part(), part());
            text += &format!("<method name=\"{name}\">");
            for (way, kinds) in [("in", takes), ("out", gives)] {
                for kind in single(kinds) {
                    text += &format!("<arg type=\"{kind}\" direction=\"{way}\"/>");
                }
            }
            text += "</method>\n";
        }
        for (name, kind) in properties
            .split_whitespace()
            .filter_map(|one| one.split_once(':'))
        {
            let access = if matches!(name, "Id" | "CurrentValue") {
                "readwrite"
            } else {
                "read"
            };
            text += &format!("<property name=\"{name}\" type=\"{kind}\" access=\"{access}\"/>\n");
        }
        text += "</interface>\n";
    }
    text + "</node>"
}

/// Splits a signature into its complete types.
fn single(mut kinds: &str) -> Vec<&str> {
    let mut all = Vec::new();
    while !kinds.is_empty() {
        let mut depth = 0;
        let end = kinds.bytes().position(|byte| {
            match byte {
                b'(' | b'{' => depth += 1,
                b')' | b'}' => depth -= 1,
                _ => {}
            }
            depth == 0 && byte != b'a'
        });
        let (one, rest) = kinds.split_at(end.map_or(kinds.len(), |end| end + 1));
        all.push(one);
        kinds = rest;
    }
    all
}
