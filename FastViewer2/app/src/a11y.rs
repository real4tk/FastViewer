// Screen readers (Narrator, NVDA) through AccessKit: the UI tree is turned into an accessibility tree with roles,
// names, values, states and actions. Actions from a screen reader arrive on any thread; they are queued and handled
// on the UI thread.
use crate::ui::*;
use crate::util::ClampOk;
use accesskit::{Action, ActionHandler, ActionRequest, ActivationHandler, Live, Node, NodeId, Rect as AkRect, Role, Toggled, TreeId, TreeInfo, TreeUpdate};
use std::sync::{Arc, Mutex};
use windows::Win32::{
    Foundation::{HWND, LPARAM, WPARAM},
    UI::WindowsAndMessaging::{PostMessageW, WM_APP},
};

pub const WM_APP_A11Y: u32 = WM_APP + 2;

pub struct A11y {
    pub adapter: accesskit_windows::Adapter,
    pub queue: Arc<Mutex<Vec<ActionRequest>>>,
}

struct Handler {
    queue: Arc<Mutex<Vec<ActionRequest>>>,
    hwnd: isize,
}
impl ActionHandler for Handler {
    fn do_action(&mut self, r: ActionRequest) {
        self.queue.lock().unwrap().push(r);
        unsafe {
            let _ = PostMessageW(Some(HWND(self.hwnd as _)), WM_APP_A11Y, WPARAM(0), LPARAM(0));
        }
    }
}

pub struct Activation<'a>(pub &'a Ui, pub &'a str);
impl ActivationHandler for Activation<'_> {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        Some(build(self.0, self.1))
    }
}

impl A11y {
    pub fn new(hwnd: HWND) -> A11y {
        let queue = Arc::new(Mutex::new(Vec::new()));
        let adapter = accesskit_windows::Adapter::new(hwnd, false, Handler { queue: queue.clone(), hwnd: hwnd.0 as isize });
        A11y { adapter, queue }
    }
}

const ITEM: u64 = 1 << 40;
pub fn node_id(id: Id) -> NodeId {
    NodeId(id as u64 + 1)
}
fn item_id(id: Id, i: usize) -> NodeId {
    NodeId(ITEM | ((id as u64) << 16) | i as u64)
}
/// Which UI node (and item) an accessibility id means.
pub fn from_node_id(n: NodeId) -> (Id, Option<usize>) {
    if n.0 & ITEM != 0 { (((n.0 & !ITEM) >> 16) as Id, Some((n.0 & 0xffff) as usize)) } else { ((n.0 - 1) as Id, None) }
}

fn bounds(ui: &Ui, r: crate::util::Rect) -> AkRect {
    let s = ui.scale as f64;
    AkRect { x0: r.x as f64 * s, y0: r.y as f64 * s, x1: r.r() as f64 * s, y1: r.b() as f64 * s }
}

pub fn build(ui: &Ui, title: &str) -> TreeUpdate {
    let mut nodes = Vec::new();
    let mut root = Node::new(Role::Window);
    root.set_label(title);
    let kids = walk_children(ui, ui.root, &mut nodes);
    root.set_children(kids);
    nodes.push((node_id(ui.root), root));
    let focus = match ui.open_menu {
        Some(m) => match &ui.n(m).kind {
            Kind::Menu { hot: Some(h), .. } => item_id(m, *h),
            _ => node_id(m),
        },
        None => ui.focus.map(node_id).unwrap_or(node_id(ui.root)),
    };
    // Only something that is in this list: AccessKit ends the program over a focus it can't find (a hidden button, a
    // closing page, a menu row without a node: second code review, 27 Dec 2026, L1)
    let known = |id: NodeId| nodes.iter().any(|(n, _)| *n == id);
    let menu = ui.open_menu.map(node_id).filter(|m| known(*m));
    let focus = if known(focus) { focus } else { menu.unwrap_or(node_id(ui.root)) };
    TreeUpdate { nodes, tree: Some(TreeInfo::new(node_id(ui.root))), tree_id: TreeId::ROOT, focus }
}

fn walk_children(ui: &Ui, id: Id, nodes: &mut Vec<(NodeId, Node)>) -> Vec<NodeId> {
    let mut out = Vec::new();
    for &c in &ui.n(id).children {
        let n = ui.n(c);
        if !n.shown || n.layer.as_ref().map(|l| l.closing).unwrap_or(false) {
            continue;
        }
        match make(ui, c, nodes) {
            Some(nid) => out.push(nid),
            None => out.extend(walk_children(ui, c, nodes)),
        }
    }
    out
}

fn make(ui: &Ui, id: Id, nodes: &mut Vec<(NodeId, Node)>) -> Option<NodeId> {
    let n = ui.n(id);
    let mut a = match &n.kind {
        _ if ui.modal.as_ref().map(|m| m.card) == Some(id) => {
            let mut a = Node::new(Role::Dialog);
            a.set_modal();
            a
        }
        Kind::Peek { .. } => return None, // (a picture for the eye; the time under it is read)
        Kind::Panel { .. } | Kind::Spacer if n.name.is_empty() => return None,
        Kind::Panel { .. } | Kind::Spacer => Node::new(Role::Group),
        Kind::Label { text, .. } => {
            let mut a = Node::new(Role::Label);
            a.set_value(text.as_str());
            a
        }
        Kind::Subs { text, en, .. } => {
            let mut a = Node::new(Role::Label);
            let v = if en.is_empty() { text.clone() } else if text.is_empty() { en.clone() } else { format!("{text}
{en}") };
            a.set_value(v.as_str());
            a
        }
        Kind::Rich(r) => {
            let mut a = Node::new(if r.press { Role::Button } else { Role::Label });
            if r.press {
                a.add_action(Action::Click);
            } else {
                a.set_value(r.words());
            }
            a
        }
        Kind::Button { label, toggle, .. } => {
            let mut a = Node::new(Role::Button);
            if n.name.is_empty() {
                a.set_label(label.as_str());
            }
            if let Some(t) = toggle {
                a.set_toggled(if *t { Toggled::True } else { Toggled::False });
            }
            a.add_action(Action::Click);
            a
        }
        Kind::Swatch { on, .. } => {
            let mut a = Node::new(Role::Button);
            if *on {
                a.set_toggled(Toggled::True);
            }
            a.add_action(Action::Click);
            a
        }
        Kind::LookCard { title, on, .. } => {
            let mut a = Node::new(Role::RadioButton);
            if n.name.is_empty() {
                a.set_label(title.as_str());
            }
            a.set_toggled(if *on { Toggled::True } else { Toggled::False });
            a.add_action(Action::Click);
            a
        }
        Kind::ColorPad { .. } => Node::new(Role::Slider),
        Kind::Slider { value, min, max, step, .. } => {
            let mut a = Node::new(Role::Slider);
            a.set_numeric_value(*value as f64);
            a.set_min_numeric_value(*min as f64);
            a.set_max_numeric_value(*max as f64);
            if *step > 0.0 {
                a.set_numeric_value_step(*step as f64);
            }
            a.add_action(Action::Increment);
            a.add_action(Action::Decrement);
            a.add_action(Action::SetValue);
            a
        }
        Kind::Switch { on, label, .. } => {
            let mut a = Node::new(Role::Switch);
            if n.name.is_empty() {
                a.set_label(label.as_str());
            }
            a.set_toggled(if *on { Toggled::True } else { Toggled::False });
            a.add_action(Action::Click);
            a
        }
        Kind::TextBox(tb) => {
            let mut a = Node::new(Role::TextInput);
            a.set_value(tb.text.as_str());
            a.set_placeholder(tb.placeholder.as_str());
            a.add_action(Action::SetValue);
            a
        }
        Kind::Scroll(_) => Node::new(Role::ScrollView),
        Kind::Grid(g) => {
            // one node for the whole grid (thousands of tiles are not a tree): it says how many files there are and
            // which one the mark is on
            let mut a = Node::new(Role::ListBox);
            if let Some(i) = g.sel.filter(|&i| i < g.tiles.len()) {
                a.set_value(fvlang::tf("name.tileOf", &[("name", &(g.tiles[i].name).to_string()), ("i", &(i + 1).to_string()), ("n", &g.tiles.len().to_string())]));
            } else {
                a.set_value(fvlang::tn("name.files", (g.tiles.len()) as i64, &[]));
            }
            a
        }
        Kind::List { items, sel, row, rail, .. } => {
            let mut a = Node::new(if *rail { Role::TabList } else { Role::ListBox });
            let mut ch = Vec::new();
            for (i, it) in items.iter().enumerate() {
                let mut o = Node::new(if *rail { Role::Tab } else { Role::ListBoxOption });
                o.set_label(it.as_str());
                o.set_selected(*sel == Some(i));
                o.add_action(Action::Click);
                let y = n.rect.y + i as f32 * *row;
                o.set_bounds(bounds(ui, crate::util::Rect::new(n.rect.x, y, n.rect.w, *row)));
                nodes.push((item_id(id, i), o));
                ch.push(item_id(id, i));
            }
            a.set_children(ch);
            a
        }
        Kind::Menu { items, .. } => {
            let mut a = Node::new(Role::Menu);
            let mut ch = Vec::new();
            let mut y = n.rect.y + ui.theme.menu_pad;
            for (i, it) in items.iter().enumerate() {
                let h = it.height(ui.theme.item_h);
                let role = match it.kind {
                    ItemKind::Item => Role::MenuItem,
                    ItemKind::Check(_) => Role::MenuItemCheckBox,
                    // (a row that opens a side menu, and one of two halves, had no node: a screen reader was sent to a
                    // row it didn't know, and FastViewer closed: second code review)
                    ItemKind::Sub(_) | ItemKind::Pair(_) => Role::MenuItem,
                    _ => {
                        y += h;
                        continue;
                    }
                };
                let mut o = Node::new(role);
                o.set_label(it.label.as_str());
                if !it.key.is_empty() {
                    o.set_keyboard_shortcut(it.key.as_str());
                }
                if let ItemKind::Check(c) = it.kind {
                    o.set_toggled(if c { Toggled::True } else { Toggled::False });
                }
                if !it.enabled {
                    o.set_disabled();
                }
                o.add_action(Action::Click);
                o.set_bounds(bounds(ui, crate::util::Rect::new(n.rect.x, y, n.rect.w, h)));
                nodes.push((item_id(id, i), o));
                ch.push(item_id(id, i));
                y += h;
            }
            a.set_children(ch);
            a
        }
        Kind::Toast { text, .. } => {
            let mut a = Node::new(Role::Alert);
            a.set_label(text.as_str());
            a.set_live(Live::Polite);
            a
        }
        Kind::Tooltip { text } => {
            let mut a = Node::new(Role::Tooltip);
            a.set_label(text.as_str());
            a
        }
        Kind::Image { .. } => Node::new(Role::Image),
        Kind::Dropdown { options, sel } => {
            let mut a = Node::new(Role::ComboBox);
            a.set_value(options.get(*sel).map(|s| s.as_str()).unwrap_or(""));
            a.set_expanded(ui.open_menu.map(|m| matches!(ui.n(m).kind, Kind::Menu { owner, .. } if owner == id)).unwrap_or(false));
            a.add_action(Action::Click);
            a
        }
        Kind::Segmented { options, sel, .. } => {
            let mut a = Node::new(Role::RadioGroup);
            let mut ch = Vec::new();
            let w = n.rect.w / options.len().max(1) as f32;
            for (i, o) in options.iter().enumerate() {
                let mut r = Node::new(Role::RadioButton);
                r.set_label(o.as_str());
                r.set_toggled(if i == *sel { Toggled::True } else { Toggled::False });
                r.add_action(Action::Click);
                r.set_bounds(bounds(ui, crate::util::Rect::new(n.rect.x + i as f32 * w, n.rect.y, w, n.rect.h)));
                nodes.push((item_id(id, i), r));
                ch.push(item_id(id, i));
            }
            a.set_children(ch);
            a
        }
        Kind::KeyBox { keys, listening } => {
            let mut a = Node::new(Role::Button);
            a.set_value(if *listening { fvlang::t("key.press") } else if keys.is_empty() { fvlang::t("key.none") } else { keys.as_str() });
            a.add_action(Action::Click);
            a
        }
        Kind::Progress { value, segments, .. } => {
            let mut a = Node::new(Role::ProgressIndicator);
            if let Some(v) = value {
                if *segments > 1 {
                    a.set_numeric_value(*v as f64 + 1.0);
                    a.set_min_numeric_value(1.0);
                    a.set_max_numeric_value(*segments as f64);
                } else {
                    a.set_numeric_value((*v as f64 * 100.0).round());
                    a.set_min_numeric_value(0.0);
                    a.set_max_numeric_value(100.0);
                }
            }
            a
        }
    };
    if !n.name.is_empty() {
        a.set_label(n.name.as_str());
    }
    if !n.tip.is_empty() && n.tip != n.name {
        a.set_description(n.tip.as_str());
    }
    if !n.enabled {
        a.set_disabled();
    }
    if n.focusable {
        a.add_action(Action::Focus);
    }
    a.set_bounds(bounds(ui, n.rect));
    if !matches!(n.kind, Kind::List { .. } | Kind::Menu { .. } | Kind::Segmented { .. }) {
        let kids = walk_children(ui, id, nodes);
        if !kids.is_empty() {
            a.set_children(kids);
        }
    }
    nodes.push((node_id(id), a));
    Some(node_id(id))
}

/// Applies a screen reader's request on the UI thread.
pub fn perform(ui: &mut Ui, r: &ActionRequest) {
    let (id, item) = from_node_id(r.target_node);
    if !ui.alive(id) {
        return;
    }
    match (r.action, item) {
        (Action::Focus, None) => {
            ui.focus_visible = true;
            ui.set_focus(Some(id));
        }
        (Action::Click, None) => ui.activate(id),
        (Action::Click, Some(i)) => {
            if let Kind::List { sel, sel_y, row, .. } = &mut ui.nm(id).kind {
                *sel = Some(i);
                sel_y.set(i as f32 * *row);
                ui.events.push(Ev::Select(id, i));
                ui.changed(id);
            } else if matches!(ui.n(id).kind, Kind::Menu { .. }) {
                ui.menu_choose(id, i);
            } else if let Kind::Segmented { sel, sel_x, .. } = &mut ui.nm(id).kind {
                *sel = i;
                sel_x.set(i as f32);
                ui.events.push(Ev::Select(id, i));
                ui.changed(id);
            }
        }
        (Action::Increment | Action::Decrement, None) => {
            if let Kind::Slider { value, step, min, max, .. } = ui.n(id).kind {
                let st = if step > 0.0 { step } else { (max - min) / 20.0 };
                let v = value + if r.action == Action::Increment { st } else { -st };
                ui.set_value(id, v, true);
                ui.events.push(Ev::Value(id, v.clamp_ok(min, max)));
            }
        }
        (Action::SetValue, None) => match &r.data {
            Some(accesskit::ActionData::NumericValue(v)) => {
                ui.set_value(id, *v as f32, true);
                ui.events.push(Ev::Value(id, *v as f32));
            }
            Some(accesskit::ActionData::Value(s)) => {
                if let Kind::TextBox(tb) = &mut ui.nm(id).kind {
                    tb.set(s);
                    ui.events.push(Ev::Text(id));
                    ui.changed(id);
                }
            }
            _ => {}
        },
        _ => {}
    }
}
