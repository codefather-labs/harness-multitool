//! What keys and clicks do to the view model. The library decides the local effect (move a
//! selection, edit the composer) and reports what the app must do next (open a session, leave
//! the splash); the app fetches the data for the next screen, the view model never does.

use crate::model::{AppState, Mode, StartupPanel, TabMark, Workspace};
use crate::view::{Drawn, Target};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Enter,
    Esc,
    Up,
    Down,
    Left,
    Right,
    Tab,
    Backspace,
    Delete,
    PageUp,
    PageDown,
    Home,
    End,
    Char(char),
    /// A letter with Ctrl held.
    Ctrl(char),
    /// A key with Alt held.
    Alt(char),
}

/// What the app has to do after an input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Handled inside the view model (or ignored).
    Stay,
    Quit,
    /// The splash was confirmed: show the startup page.
    LeaveSplash,
    /// Esc on the startup/resume page: return to an open session if `/resume` parked one.
    CancelStartup,
    /// Open recent session `i` of the startup page.
    OpenSession(usize),
    /// Run quick action `i` of the startup page.
    Action(usize),
    OpenSettings,
    /// Text was selected with the mouse and the button released: copy it (CON-188).
    Copy(crate::selection::Selection),
}

/// How long a second Ctrl+C counts as meaning it.
pub const QUIT_AGAIN: std::time::Duration = std::time::Duration::from_secs(2);

/// Ctrl+C (CON-86): with a run on it stops the run, as Esc does, and what is queued goes next.
/// With none, a session asks for it again, so one meant for a run that just ended closes nothing.
/// Elsewhere it quits. `idle_press` is when it last asked.
pub fn interrupt(s: &mut AppState, idle_press: &mut Option<std::time::Instant>, now: std::time::Instant) -> Outcome {
    let Mode::Session(w) = &mut s.mode else { return Outcome::Quit };
    if !w.live {
        return Outcome::Quit;
    }
    if w.view().generating {
        let tab = w.tabs[w.active].id;
        w.outbox.push(crate::model::Outgoing::Stop { tab });
        // Said at once, whatever it takes to take effect.
        if let Some(activity) = &mut w.view_mut().activity {
            activity.state = "Stopping".to_string();
        }
        return Outcome::Stay;
    }
    if idle_press.is_some_and(|at| now.duration_since(at) < QUIT_AGAIN) {
        *idle_press = None;
        return crate::overlay::ask_leave(w);
    }
    *idle_press = Some(now);
    w.toast = Some(crate::model::Toast { kind: crate::model::InboundKind::System, from: "harness".to_string(), text: "Ctrl+C again to quit".to_string() });
    Outcome::Stay
}

pub fn key(s: &mut AppState, k: Key) -> Outcome {
    if k == Key::Esc && !matches!(s.mode, Mode::Session(_)) {
        return Outcome::Quit;
    }
    match &mut s.mode {
        Mode::Splash(_) => match k {
            Key::Enter | Key::Char(' ') => Outcome::LeaveSplash,
            _ => Outcome::Stay,
        },
        Mode::Startup(v) => {
            let (len, sel) = match v.focus {
                StartupPanel::Sessions => (v.sessions.len(), &mut v.selected_session),
                StartupPanel::Actions => (v.actions.len(), &mut v.selected_action),
            };
            match k {
                Key::Up if *sel > 0 => *sel -= 1,
                Key::Down if *sel + 1 < len => *sel += 1,
                Key::Tab | Key::Left | Key::Right => {
                    v.focus = match v.focus {
                        StartupPanel::Sessions => StartupPanel::Actions,
                        StartupPanel::Actions => StartupPanel::Sessions,
                    }
                }
                Key::Enter => {
                    return match v.focus {
                        StartupPanel::Sessions => Outcome::OpenSession(v.selected_session),
                        StartupPanel::Actions => Outcome::Action(v.selected_action),
                    };
                }
                Key::Esc => return Outcome::CancelStartup,
                Key::Char(c) => {
                    if let Some(i) = v.actions.iter().position(|a| a.key == c) {
                        v.focus = StartupPanel::Actions;
                        v.selected_action = i;
                        return Outcome::Action(i);
                    }
                }
                _ => {}
            }
            Outcome::Stay
        }
        Mode::Session(w) => {
            // A key clears the selection; Esc does only that (CON-188).
            if w.selection.take().is_some() && k == Key::Esc {
                return Outcome::Stay;
            }
            if let Some(o) = crate::overlay::key(w, k) {
                return o;
            }
            if answer_question(w, k) {
                return Outcome::Stay;
            }
            match k {
                Key::Enter => {
                    if crate::debug::submit(w) == crate::debug::Sent::Quit {
                        return crate::overlay::ask_leave(w);
                    }
                }
                Key::Backspace => w.view_mut().composer.backspace(),
                Key::Delete => w.view_mut().composer.delete(),
                Key::Char(c) => w.view_mut().composer.insert(c.encode_utf8(&mut [0; 4])),
                Key::Left => w.view_mut().composer.left(),
                Key::Right => w.view_mut().composer.right(),
                // Esc stops a generating agent, else closes the toast; the session itself is
                // left with /exit or Ctrl+C twice.
                Key::Esc if w.live && w.view().generating => {
                    let tab = w.tabs[w.active].id;
                    w.outbox.push(crate::model::Outgoing::Stop { tab });
                }
                Key::Esc => w.toast = None,
                // The last queued message comes back to be changed, or dropped.
                Key::Up if w.view().composer.text.is_empty() && w.view().queued.iter().any(|q| matches!(q, harness_api::PendingMessage::User { .. })) => {
                    let tab = w.tabs[w.active].id;
                    if let Some(at) = w.view().queued.iter().rposition(|q| matches!(q, harness_api::PendingMessage::User { .. }))
                        && let harness_api::PendingMessage::User { text } = w.view_mut().queued.remove(at)
                    {
                        w.view_mut().composer.text = text.clone();
                        w.outbox.push(crate::model::Outgoing::Unqueue { tab, text });
                    }
                }
                Key::PageUp => scroll_view(w, 10),
                Key::PageDown => scroll_view(w, -10),
                // With text they move in it; with none they move the transcript.
                Key::Home if !w.view().composer.text.is_empty() => w.view_mut().composer.home(),
                Key::End if !w.view().composer.text.is_empty() => w.view_mut().composer.end(),
                Key::Up if w.view_mut().composer.vertical(true) => {}
                Key::Down if w.view_mut().composer.vertical(false) => {}
                // On the top or last row: the messages sent before (CON-199).
                Key::Up | Key::Down => {
                    let sent = sent_texts(w.view());
                    let composer = &mut w.view_mut().composer;
                    if k == Key::Up { composer.history_back(&sent) } else { composer.history_forward(&sent) };
                }
                Key::Home => scroll_view(w, 100_000),
                Key::End => {
                    w.view_mut().scroll = 0;
                }
                Key::Ctrl('t') => {
                    let title = format!("session-{}", w.tabs.len() + 1);
                    crate::debug::open_tab(w, &title);
                }
                Key::Ctrl('w') => close_tab(w),
                // The newest flowchart instance, for hands on the keyboard.
                Key::Ctrl('g') => {
                    if let Some(v) = w.view_mut().transcript.iter_mut().rev().find_map(|it| match it {
                        crate::model::Item::FlowInstance(v) => Some(v),
                        _ => None,
                    }) {
                        v.expanded = !v.expanded;
                        v.pulse = 0;
                        v.pulse_until_ms = None;
                    }
                }
                // The newest reasoning, for hands on the keyboard.
                Key::Ctrl('o') => {
                    let newest = w.view_mut().transcript.iter_mut().rev().find_map(|it| match it {
                        crate::model::Item::Turn { attached, .. } => attached.iter_mut().rev().find_map(|a| match a {
                            crate::model::Item::Thinking(v) if !v.live => Some(v),
                            _ => None,
                        }),
                        _ => None,
                    });
                    if let Some(v) = newest {
                        v.expanded = !v.expanded;
                    }
                }
                Key::Alt(c) if c.is_ascii_digit() && c != '0' => switch_tab(w, c as usize - '1' as usize),
                _ => {}
            }
            Outcome::Stay
        }
    }
}

/// The map event at `item` (`sub` inside a turn), mutably.
fn map_event(w: &mut Workspace, item: usize, sub: Option<usize>) -> Option<&mut crate::model::Item> {
    use crate::model::Item;
    let it = w.view_mut().transcript.get_mut(item)?;
    match (it, sub) {
        (Item::Turn { attached, .. }, Some(i)) => attached.get_mut(i),
        (it, None) => Some(it),
        _ => None,
    }
}

fn map_pan(w: &mut Workspace, item: usize, sub: Option<usize>) -> Option<(u16, u16)> {
    match map_event(w, item, sub)? {
        crate::model::Item::MindMap(e) => Some(e.pan),
        crate::model::Item::Flowchart(e) => Some(e.pan),
        _ => None,
    }
}

/// The mouse moved with the button held: a map being dragged follows it; anywhere else the
/// text from the press to the pointer is selected (CON-188).
pub fn drag(s: &mut AppState, col: u16, row: u16) {
    let Mode::Session(w) = &mut s.mode else { return };
    let Some(mut d) = w.drag else {
        if let Some(anchor) = w.press
            && (anchor != (col, row) || w.selection.is_some())
        {
            w.selection = Some(crate::selection::Selection { anchor, head: (col, row) });
        }
        return;
    };
    let (dx, dy) = (col as i32 - d.at.0 as i32, row as i32 - d.at.1 as i32);
    if dx == 0 && dy == 0 {
        return;
    }
    d.moved = true;
    w.drag = Some(d);
    // Dragging right shows what is to the left: the pan goes down.
    let limit = if d.part.is_none() { d.limit } else { (u16::MAX, u16::MAX) };
    let pan = ((d.pan.0 as i32 - dx).clamp(0, limit.0 as i32) as u16, (d.pan.1 as i32 - dy).clamp(0, limit.1 as i32) as u16);
    match map_event(w, d.item, d.sub) {
        Some(crate::model::Item::MindMap(e)) => e.pan = pan,
        Some(crate::model::Item::Flowchart(e)) => e.pan = pan,
        _ => {}
    }
}

/// The button was released: a press that did not move on a map part unfolds (or folds) it; a
/// selection made by the drag is to be copied (CON-188), and stays drawn until a key or a press.
pub fn release(s: &mut AppState) -> Outcome {
    let Mode::Session(w) = &mut s.mode else { return Outcome::Stay };
    w.press = None;
    if let Some(sel) = w.selection
        && !sel.is_empty()
    {
        return Outcome::Copy(sel);
    }
    if let Some(d) = w.drag.take()
        && !d.moved
        && let Some(part) = d.part
    {
        toggle_map_part(w, d.item, d.sub, part);
    }
    Outcome::Stay
}

/// Unfolds the journal entries of a map part beside its map, or folds them when that part is
/// already open (journal#262).
fn toggle_map_part(w: &mut Workspace, item: usize, sub: Option<usize>, element: crate::model::MapElement) {
    use crate::model::{Item, MapElement};
    if element == MapElement::Instance {
        if let Some(Item::FlowInstance(v)) = w.view_mut().transcript.get_mut(item) {
            v.expanded = !v.expanded;
            v.pulse = 0;
            v.pulse_until_ms = None;
        }
        return;
    }
    if element == MapElement::Thinking {
        if let Some(Item::Turn { attached, .. }) = w.view_mut().transcript.get_mut(item)
            && let Some(Item::Thinking(v)) = sub.and_then(|s| attached.get_mut(s))
        {
            v.expanded = !v.expanded;
        }
        return;
    }
    // The entries the open part shows: a click on one of their headers inside the ticket
    // only moves the focus.
    let refs = |e: &Item, open: MapElement| -> Vec<u32> {
        match (e, open) {
            (_, MapElement::Entry(id)) => vec![id],
            (Item::MindMap(m), MapElement::Node(i)) => m.map.nodes.get(i).map(|n| n.refs.clone()).unwrap_or_default(),
            (Item::Flowchart(f), MapElement::Node(i)) => f.chart.nodes.get(i).map(|n| n.refs.clone()).unwrap_or_default(),
            (Item::Flowchart(f), MapElement::Arrow(i)) => f.chart.arrows.get(i).map(|a| a.refs.clone()).unwrap_or_default(),
            _ => vec![],
        }
    };
    let Some(target) = map_event(w, item, sub) else { return };
    let open = match target {
        Item::MindMap(e) => e.open,
        Item::Flowchart(e) => e.open,
        _ => return,
    };
    let (new_open, new_focus) = match (open, element) {
        (Some(o), e) if o == e => (None, None),
        (Some(o), MapElement::Entry(id)) if o != MapElement::Entry(id) && refs(target, o).contains(&id) => (Some(o), Some(id)),
        (_, MapElement::Entry(id)) => (Some(element), Some(id)),
        (_, e) => (Some(e), refs(target, e).first().copied()),
    };
    // Only one ticket in the whole transcript: opening this one folds any other.
    if new_open.is_some() {
        for it in w.view_mut().transcript.iter_mut() {
            let mut fold = |it: &mut Item| match it {
                Item::MindMap(e) => (e.open, e.focus) = (None, None),
                Item::Flowchart(e) => (e.open, e.focus) = (None, None),
                _ => {}
            };
            if let Item::Turn { attached, .. } = it {
                attached.iter_mut().for_each(&mut fold);
            } else {
                fold(it);
            }
        }
    }
    match map_event(w, item, sub) {
        Some(Item::MindMap(e)) => (e.open, e.focus) = (new_open, new_focus),
        Some(Item::Flowchart(e)) => (e.open, e.focus) = (new_open, new_focus),
        _ => {}
    }
}

/// Shows tab `i`; its unread mark is cleared because its messages are now in view.
fn switch_tab(w: &mut Workspace, i: usize) {
    if i < w.tabs.len() {
        w.active = i;
        w.tabs[i].mark = TabMark::None;
    }
}

/// Closes the active tab and ends its session at once, a run in it stopped (journal#1690). The
/// last one is closed too, and a new empty session tab takes its place: a window always has a tab.
fn close_tab(w: &mut Workspace) {
    let closing = w.tabs[w.active].id;
    if w.live {
        w.outbox.push(crate::model::Outgoing::CloseTab { tab: closing });
    }
    if w.tabs.len() == 1 {
        crate::debug::open_tab(w, "session-1");
    }
    let at = w.tabs.iter().position(|t| t.id == closing).unwrap_or(w.active);
    w.tabs.remove(at);
    w.active = w.active.min(w.tabs.len() - 1);
}

/// Scrolls the active transcript by `rows` (positive: back in time). The view clamps it to
/// the transcript's height when drawing.
pub fn scroll(s: &mut AppState, rows: i32) {
    if let Mode::Session(w) = &mut s.mode {
        scroll_view(w, rows);
    }
}

fn scroll_view(w: &mut Workspace, rows: i32) {
    // The conversation editor's wheel moves its cursor (CON-189).
    if let Some(crate::model::Overlay::ChatEdit(e)) = &mut w.overlay {
        crate::chat_edit::wheel(e, rows);
        return;
    }
    // An open Provider dropdown (`Default model` or `Context window`) scrolls its own choices.
    if let Some(crate::model::Overlay::Settings(s)) = &mut w.overlay
        && crate::overlay::dropdown_wheel(s, rows)
    {
        return;
    }
    let v = w.view_mut();
    v.scroll = (v.scroll as i64 + rows as i64).clamp(0, 100_000) as usize;
}

/// How many columns one sideways wheel step pans a map.
pub const PAN_STEP: i32 = 4;

/// A sideways wheel (or Shift with the wheel) over a map pans it by `columns` (journal#886), within
/// the map's limit; true when a map was there to take it. Elsewhere it does nothing.
pub fn pan_at(s: &mut AppState, drawn: &Drawn, col: u16, row: u16, columns: i32) -> bool {
    use crate::model::{Item, MapElement};
    let Mode::Session(w) = &mut s.mode else { return false };
    if w.overlay.is_some() {
        return false;
    }
    // The map's area under the pointer, which carries its limit; its parts lie inside it.
    let area = drawn.hits.iter().rev().find_map(|h| match h.target {
        Target::MapPart { item, sub, element: MapElement::Area(x, y) } if col >= h.rect.x && col < h.rect.x + h.rect.width && row >= h.rect.y && row < h.rect.y + h.rect.height => Some((item, sub, (x, y))),
        _ => None,
    });
    let Some((item, sub, limit)) = area else { return false };
    let Some(pan) = map_pan(w, item, sub) else { return false };
    let x = (pan.0 as i32 + columns).clamp(0, limit.0 as i32) as u16;
    match map_event(w, item, sub) {
        Some(Item::MindMap(e)) => e.pan = (x, pan.1),
        Some(Item::Flowchart(e)) => e.pan = (x, pan.1),
        _ => return false,
    }
    true
}

/// A left click at a cell, against what the last draw reported.
pub fn click(s: &mut AppState, drawn: &Drawn, col: u16, row: u16) -> Outcome {
    // A press clears the selection and may start a new one (CON-188).
    if let Mode::Session(w) = &mut s.mode {
        w.selection = None;
        w.press = Some((col, row));
    }
    let Some(target) = drawn.hit(col, row) else { return Outcome::Stay };
    match (&mut s.mode, target) {
        (Mode::Splash(_), Target::SplashOk) => Outcome::LeaveSplash,
        (Mode::Startup(v), Target::Session(i)) => {
            v.focus = StartupPanel::Sessions;
            v.selected_session = i;
            Outcome::OpenSession(i)
        }
        (Mode::Startup(v), Target::Action(i)) => {
            v.focus = StartupPanel::Actions;
            v.selected_action = i;
            Outcome::Action(i)
        }
        (Mode::Session(w), t) if w.overlay.is_some() => crate::overlay::click(w, t),
        (Mode::Session(w), Target::MapPart { item, sub, element }) => {
            // A press on a map: a drag until the release; a release without moving on a part
            // (a ref, a node, an arrow) unfolds its journal entries.
            let pan = map_pan(w, item, sub).unwrap_or((0, 0));
            let (limit, part) = match element {
                crate::model::MapElement::Area(x, y) => ((x, y), None),
                other => ((u16::MAX, u16::MAX), Some(other)),
            };
            w.drag = Some(crate::model::Drag { item, sub, at: (col, row), pan, limit, part, moved: false });
            Outcome::Stay
        }
        (Mode::Session(w), Target::Settings) => {
            crate::overlay::open_settings(w);
            Outcome::Stay
        }
        (Mode::Session(w), Target::Dashboard) => {
            crate::debug::open_dashboard(w);
            Outcome::Stay
        }
        (Mode::Session(w), Target::Tab(i)) => {
            switch_tab(w, i);
            Outcome::Stay
        }
        (Mode::Session(w), Target::NewTab) => {
            let title = format!("session-{}", w.tabs.len() + 1);
            crate::debug::open_tab(w, &title);
            Outcome::Stay
        }
        (Mode::Session(w), Target::CloseToast) => {
            w.toast = None;
            Outcome::Stay
        }
        _ => Outcome::Stay,
    }
}

/// The options of an open question, while nothing is typed: typing is the free answer. The chosen
/// label goes as the user's message, like anything else they say (CON-67).
fn answer_question(w: &mut Workspace, k: Key) -> bool {
    if !w.view().composer.text.is_empty() {
        return false;
    }
    let Some((question, cursor)) = &mut w.view_mut().question else { return false };
    let count = question.options.len();
    if count == 0 {
        return false;
    }
    let chosen = match k {
        Key::Up => {
            *cursor = (*cursor + count - 1) % count;
            return true;
        }
        Key::Down => {
            *cursor = (*cursor + 1) % count;
            return true;
        }
        Key::Enter => *cursor,
        Key::Char(c) => match c.to_digit(10) {
            Some(n) if (1..=count as u32).contains(&n) => n as usize - 1,
            _ => return false,
        },
        _ => return false,
    };
    let label = question.options[chosen].label.clone();
    w.view_mut().question = None;
    w.view_mut().composer.text = label;
    crate::debug::submit(w);
    true
}


/// The messages the user sent in this tab, oldest first, as they were typed (CON-199).
fn sent_texts(v: &crate::model::SessionView) -> Vec<String> {
    v.transcript.iter().filter_map(|it| match it {
        crate::model::Item::Turn { role: crate::model::Role::User, lines, .. } => Some(lines.join("\n")),
        _ => None,
    }).filter(|t| !t.trim().is_empty()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures;

    /// journal#1380: Settings opened with the ⚙ button asks for the active tab's project
    /// callbacks, as /settings does; it did not, and the page said none.
    #[test]
    fn the_settings_button_asks_for_the_project_callbacks() {
        use ratatui::{Terminal, backend::TestBackend};
        let t = crate::theme::Theme::builtin("dark").unwrap();
        let mut s = fixtures::maps();
        let Mode::Session(w) = &mut s.mode else { unreachable!() };
        w.live = true;
        let tab = w.tabs[w.active].id;
        let mut term = Terminal::new(TestBackend::new(170, 60)).unwrap();
        let mut drawn = Drawn::default();
        term.draw(|f| drawn = crate::draw(f, &s, &t)).unwrap();
        let button = drawn.hits.iter().find(|h| matches!(h.target, Target::Settings)).expect("the settings button");
        click(&mut s, &drawn, button.rect.x, button.rect.y);
        let Mode::Session(w) = &s.mode else { unreachable!() };
        assert!(matches!(w.overlay, Some(crate::model::Overlay::Settings(_))));
        assert!(w.outbox.contains(&crate::model::Outgoing::ProjectCallbacks { tab }), "{:?}", w.outbox);
    }

    /// CON-206: Dashboard sits above Settings, each its own button; a click on it, or /dashboard,
    /// asks for the project's dashboard, and Settings still opens the settings.
    #[test]
    fn the_dashboard_button_sits_above_settings_and_asks_for_the_dashboard() {
        use ratatui::{Terminal, backend::TestBackend};
        let t = crate::theme::Theme::builtin("dark").unwrap();
        let mut s = fixtures::maps();
        let Mode::Session(w) = &mut s.mode else { unreachable!() };
        w.live = true;
        let tab = w.tabs[w.active].id;
        let mut term = Terminal::new(TestBackend::new(120, 40)).unwrap();
        let mut drawn = Drawn::default();
        term.draw(|f| drawn = crate::draw(f, &s, &t)).unwrap();
        let dashboard = drawn.hits.iter().find(|h| matches!(h.target, Target::Dashboard)).expect("the dashboard button").rect;
        let settings = drawn.hits.iter().find(|h| matches!(h.target, Target::Settings)).expect("the settings button").rect;
        assert_eq!((dashboard.x, dashboard.width), (settings.x, settings.width), "one column");
        assert_eq!(dashboard.y + dashboard.height, settings.y, "Dashboard right above Settings");
        assert!(dashboard.height >= 2 && settings.height >= 3);
        let screen: String = term.backend().buffer().content().iter().map(|c| c.symbol()).collect();
        assert!(screen.contains("Dashboard") && screen.contains("Settings"));
        // One divider between them, its ends joined; the composer as low as the two buttons.
        let buf = term.backend().buffer();
        assert_eq!((buf[(settings.x, settings.y)].symbol(), buf[(settings.x + settings.width - 1, settings.y)].symbol()), ("├", "┤"));
        assert_eq!(settings.y + settings.height - dashboard.y, 5, "two buttons in five rows");
        // The composer's text at its bottom: the hint on its last row, the empty row above.
        let row = |y: u16| (0..100).map(|x| buf[(x, y)].symbol().to_string()).collect::<String>();
        assert!(row(dashboard.y + 3).contains("Enter send") && row(dashboard.y + 1).trim_matches(|c: char| c == ' ' || c == '│').is_empty(), "{}\n{}\n{}", row(dashboard.y + 1), row(dashboard.y + 2), row(dashboard.y + 3));
        click(&mut s, &drawn, dashboard.x + 1, dashboard.y + 1);
        let Mode::Session(w) = &mut s.mode else { unreachable!() };
        assert!(w.outbox.contains(&crate::model::Outgoing::OpenDashboard { tab }), "{:?}", w.outbox);
        assert!(w.overlay.is_none(), "the dashboard is not the settings");
        w.outbox.clear();
        w.view_mut().composer.text = "/dashboard".into();
        crate::debug::submit(w);
        assert!(w.outbox.contains(&crate::model::Outgoing::OpenDashboard { tab }), "{:?}", w.outbox);
        click(&mut s, &drawn, settings.x + 1, settings.y + 1);
        let Mode::Session(w) = &s.mode else { unreachable!() };
        assert!(matches!(w.overlay, Some(crate::model::Overlay::Settings(_))));
    }

    /// A session whose tab sent 'a', 'b' and 'c', with `draft` typed.
    fn sent_abc(draft: &str) -> AppState {
        let mut s = fixtures::main_session();
        let Mode::Session(w) = &mut s.mode else { unreachable!() };
        let v = w.view_mut();
        v.queued.clear();
        v.transcript.retain(|it| !matches!(it, crate::model::Item::Turn { role: crate::model::Role::User, .. }));
        for t in ["a", "b", "c"] {
            v.transcript.push(crate::model::Item::Turn { role: crate::model::Role::User, time: String::new(), lines: vec![t.into()], attached: vec![] });
        }
        v.composer.text = draft.into();
        v.composer.back = 0;
        v.composer.drawn_width.set(60);
        s
    }

    fn typed(s: &AppState) -> String {
        let Mode::Session(w) = &s.mode else { unreachable!() };
        w.view().composer.text.clone()
    }

    /// CON-199: Up on the top row goes back through what was sent, Down comes forward to the draft.
    #[test]
    fn up_and_down_walk_the_sent_messages() {
        let mut s = sent_abc("dr");
        let mut seen = Vec::new();
        for _ in 0..4 {
            key(&mut s, Key::Up);
            seen.push(typed(&s));
        }
        assert_eq!(seen, ["c", "b", "a", "a"], "back to the oldest, and it stays");
        let mut seen = Vec::new();
        for _ in 0..3 {
            key(&mut s, Key::Down);
            seen.push(typed(&s));
        }
        assert_eq!(seen, ["b", "c", "dr"], "forward, then the draft");
        key(&mut s, Key::Down);
        assert_eq!(typed(&s), "dr", "past the draft nothing happens");
    }

    /// CON-199: within a text of several rows the arrows only move the cursor.
    #[test]
    fn inside_a_text_the_arrows_move_the_cursor() {
        let mut s = sent_abc("one\ntwo\nthree");
        {
            let Mode::Session(w) = &mut s.mode else { unreachable!() };
            w.view_mut().composer.back = "three".len() + 1 + 2;
        }
        key(&mut s, Key::Up);
        assert_eq!(typed(&s), "one\ntwo\nthree", "a row up, the text as it is");
        key(&mut s, Key::Down);
        key(&mut s, Key::Down);
        assert_eq!(typed(&s), "one\ntwo\nthree");
    }

    /// CON-199: an edited recalled message is the new draft; Enter sends what is shown.
    #[test]
    fn an_edited_message_is_the_new_draft() {
        let mut s = sent_abc("");
        key(&mut s, Key::Up);
        key(&mut s, Key::Up);
        assert_eq!(typed(&s), "b");
        {
            let Mode::Session(w) = &mut s.mode else { unreachable!() };
            w.view_mut().composer.back = 0;
        }
        key(&mut s, Key::Char('x'));
        assert_eq!(typed(&s), "bx");
        key(&mut s, Key::Up);
        assert_eq!(typed(&s), "c", "a new walk from the newest");
        key(&mut s, Key::Down);
        assert_eq!(typed(&s), "bx", "the edit is the draft");
    }

    /// CON-199: a queued message still comes back first; with nothing sent, Up changes nothing.
    #[test]
    fn a_queued_message_comes_first_and_no_history_changes_nothing() {
        let mut s = sent_abc("");
        {
            let Mode::Session(w) = &mut s.mode else { unreachable!() };
            w.view_mut().queued.push(harness_api::PendingMessage::User { text: "waiting".into() });
        }
        key(&mut s, Key::Up);
        assert_eq!(typed(&s), "waiting");
        let mut s = sent_abc("draft");
        {
            let Mode::Session(w) = &mut s.mode else { unreachable!() };
            w.view_mut().transcript.clear();
        }
        key(&mut s, Key::Up);
        assert_eq!(typed(&s), "draft");
    }

    #[test]
    fn enter_leaves_the_splash() {
        let mut s = (fixtures::by_name("splash").unwrap().build)();
        assert_eq!(key(&mut s, Key::Enter), Outcome::LeaveSplash);
    }

    #[test]
    fn startup_keys_move_and_choose() {
        let mut s = (fixtures::by_name("startup").unwrap().build)();
        assert_eq!(key(&mut s, Key::Down), Outcome::Stay);
        assert_eq!(key(&mut s, Key::Enter), Outcome::Action(1));
        assert_eq!(key(&mut s, Key::Tab), Outcome::Stay);
        assert_eq!(key(&mut s, Key::Enter), Outcome::OpenSession(0));
        assert_eq!(key(&mut s, Key::Char('n')), Outcome::Action(0));
    }

    #[test]
    fn session_keys_manage_tabs_and_scroll() {
        let mut s = fixtures::welcome();
        let tabs = |s: &AppState| match &s.mode {
            Mode::Session(w) => (w.tabs.len(), w.active),
            _ => unreachable!(),
        };
        key(&mut s, Key::Ctrl('t'));
        assert_eq!(tabs(&s), (2, 1));
        key(&mut s, Key::Alt('1'));
        assert_eq!(tabs(&s), (2, 0));
        key(&mut s, Key::Ctrl('w'));
        assert_eq!(tabs(&s), (1, 0));
        let first = match &s.mode {
            Mode::Session(w) => w.tabs[0].id,
            _ => unreachable!(),
        };
        key(&mut s, Key::Ctrl('w'));
        assert_eq!(tabs(&s), (1, 0), "the last tab is replaced by a new one (journal#1690)");
        assert!(matches!(&s.mode, Mode::Session(w) if w.tabs[0].id != first), "a new tab, not the closed one");
        // A live window tells the sessions: the closed tab's session ends at once.
        if let Mode::Session(w) = &mut s.mode {
            w.live = true;
            let closing = w.tabs[0].id;
            close_tab(w);
            assert!(w.outbox.iter().any(|o| matches!(o, crate::model::Outgoing::CloseTab { tab } if *tab == closing)), "{:?}", w.outbox);
            w.live = false;
        }
        assert_eq!(key(&mut s, Key::Esc), Outcome::Stay, "Esc does not quit a session");
        for c in "/exit".chars() {
            key(&mut s, Key::Char(c));
        }
        assert_eq!(key(&mut s, Key::Enter), Outcome::Quit, "/exit quits");
    }

    #[test]
    fn a_click_on_a_drawn_ref_chip_reaches_its_map() {
        use crate::model::{Item, MapElement};
        use ratatui::{Terminal, backend::TestBackend};
        let t = crate::theme::Theme::builtin("dark").unwrap();
        let mut s = fixtures::maps();
        let mut term = Terminal::new(TestBackend::new(170, 120)).unwrap();
        let mut drawn = Drawn::default();
        term.draw(|f| drawn = crate::draw(f, &s, &t)).unwrap();
        let chip = drawn
            .hits
            .iter()
            .find(|h| matches!(h.target, Target::MapPart { element: MapElement::Entry(137), sub: Some(2), .. }))
            .expect("the #137 chip of the mind map is clickable");
        click(&mut s, &drawn, chip.rect.x, chip.rect.y);
        release(&mut s);
        let open = match &s.mode {
            Mode::Session(w) => match &w.view().transcript[0] {
                Item::Turn { attached, .. } => match &attached[2] {
                    Item::MindMap(e) => e.open,
                    _ => unreachable!(),
                },
                _ => unreachable!(),
            },
            _ => unreachable!(),
        };
        assert_eq!(open, Some(MapElement::Entry(137)), "the click unfolded #137");
    }

    #[test]
    fn dragging_a_map_pans_it_and_a_drag_unfolds_nothing() {
        use crate::model::{Item, MapElement};
        use ratatui::{Terminal, backend::TestBackend};
        let t = crate::theme::Theme::builtin("dark").unwrap();
        let mut s = fixtures::maps();
        let mut term = Terminal::new(TestBackend::new(170, 120)).unwrap();
        let mut drawn = Drawn::default();
        term.draw(|f| drawn = crate::draw(f, &s, &t)).unwrap();
        // The gallery flowchart (attached item 0) is wider than the room beside its ticket.
        let area = drawn
            .hits
            .iter()
            .find(|h| matches!(h.target, Target::MapPart { sub: Some(0), element: MapElement::Area(x, _), .. } if x > 0))
            .expect("the flowchart beside its ticket can be panned");
        let MapElement::Area(limit, _) = (match area.target {
            Target::MapPart { element, .. } => element,
            _ => unreachable!(),
        }) else {
            unreachable!()
        };
        let pan = |s: &AppState| match &s.mode {
            Mode::Session(w) => match &w.view().transcript[0] {
                Item::Turn { attached, .. } => match &attached[0] {
                    Item::Flowchart(e) => (e.pan, e.open),
                    _ => unreachable!(),
                },
                _ => unreachable!(),
            },
            _ => unreachable!(),
        };
        let (x, y) = (area.rect.x + area.rect.width / 2, area.rect.y + 1);
        // Find a cell of the area that is not a part (so the press starts a pure drag).
        assert!(matches!(drawn.hit(x, y), Some(Target::MapPart { .. })));
        click(&mut s, &drawn, x, y);
        drag(&mut s, x - 10, y);
        release(&mut s);
        assert_eq!(pan(&s).0, (10.min(limit), 0), "dragging left by 10 shows 10 columns more");
        click(&mut s, &drawn, x, y);
        drag(&mut s, x.saturating_sub(1000), y);
        release(&mut s);
        assert_eq!(pan(&s).0.0, limit, "the pan stops at the map's edge");
        assert!(pan(&s).1.is_some(), "a drag leaves the open ticket as it was");
        assert!(matches!(&s.mode, Mode::Session(w) if w.selection.is_none()), "a drag on a map selects nothing (CON-188)");
    }

    /// CON-188: a press and a drag selects text, its release asks to copy it; a press with no drag
    /// is a click; Esc, typing or a new press clears the selection.
    #[test]
    fn a_drag_selects_text_and_its_release_copies_it() {
        use crate::selection::Selection;
        use ratatui::{Terminal, backend::TestBackend};
        let t = crate::theme::Theme::builtin("dark").unwrap();
        let mut s = fixtures::welcome();
        let mut term = Terminal::new(TestBackend::new(120, 34)).unwrap();
        let mut drawn = Drawn::default();
        term.draw(|f| drawn = crate::draw(f, &s, &t)).unwrap();
        let sel = |s: &AppState| match &s.mode {
            Mode::Session(w) => w.selection,
            _ => unreachable!(),
        };
        // A press with no drag: a click, nothing selected, nothing to copy.
        click(&mut s, &drawn, 10, 5);
        assert_eq!(release(&mut s), Outcome::Stay);
        assert_eq!(sel(&s), None);
        // A press and a drag: selected from the press to the pointer, copied on release.
        click(&mut s, &drawn, 10, 5);
        drag(&mut s, 30, 6);
        assert_eq!(sel(&s), Some(Selection { anchor: (10, 5), head: (30, 6) }));
        assert_eq!(release(&mut s), Outcome::Copy(Selection { anchor: (10, 5), head: (30, 6) }));
        assert!(sel(&s).is_some(), "it stays drawn after the release");
        // A drag after the release, with no press, selects nothing more.
        drag(&mut s, 40, 7);
        assert_eq!(sel(&s), Some(Selection { anchor: (10, 5), head: (30, 6) }));
        // Esc clears it, and does nothing else.
        assert_eq!(key(&mut s, Key::Esc), Outcome::Stay);
        assert_eq!(sel(&s), None);
        // Typing clears it and types.
        click(&mut s, &drawn, 10, 5);
        drag(&mut s, 12, 5);
        release(&mut s);
        key(&mut s, Key::Char('x'));
        assert_eq!(sel(&s), None);
        assert!(matches!(&s.mode, Mode::Session(w) if w.view().composer.text.ends_with('x')), "the key was typed");
        // A new press clears it.
        click(&mut s, &drawn, 10, 5);
        drag(&mut s, 12, 5);
        release(&mut s);
        click(&mut s, &drawn, 50, 9);
        assert_eq!(sel(&s), None);
    }

    /// journal#886: a sideways wheel over a map pans it, within its limit; elsewhere it does nothing.
    #[test]
    fn a_sideways_wheel_over_a_map_pans_it() {
        use crate::model::{Item, MapElement};
        use ratatui::{Terminal, backend::TestBackend};
        let t = crate::theme::Theme::builtin("dark").unwrap();
        let mut s = fixtures::maps();
        let mut term = Terminal::new(TestBackend::new(170, 120)).unwrap();
        let mut drawn = Drawn::default();
        term.draw(|f| drawn = crate::draw(f, &s, &t)).unwrap();
        let area = drawn
            .hits
            .iter()
            .find(|h| matches!(h.target, Target::MapPart { sub: Some(0), element: MapElement::Area(x, _), .. } if x > 0))
            .expect("a map wider than its room");
        let Target::MapPart { element: MapElement::Area(limit, _), .. } = area.target else { unreachable!() };
        let pan = |s: &AppState| match &s.mode {
            Mode::Session(w) => match &w.view().transcript[0] {
                Item::Turn { attached, .. } => match &attached[0] {
                    Item::Flowchart(e) => e.pan,
                    _ => unreachable!(),
                },
                _ => unreachable!(),
            },
            _ => unreachable!(),
        };
        let (x, y) = (area.rect.x + 1, area.rect.y + 1);
        assert!(pan_at(&mut s, &drawn, x, y, PAN_STEP));
        assert_eq!(pan(&s).0, (PAN_STEP as u16).min(limit), "one step right");
        for _ in 0..1000 {
            pan_at(&mut s, &drawn, x, y, PAN_STEP);
        }
        assert_eq!(pan(&s).0, limit, "stops at the map's edge");
        for _ in 0..1000 {
            pan_at(&mut s, &drawn, x, y, -PAN_STEP);
        }
        assert_eq!(pan(&s).0, 0, "and back to its start");
        assert!(!pan_at(&mut s, &drawn, 0, 0, PAN_STEP), "outside a map nothing pans");
    }

    #[test]
    fn only_one_ticket_and_one_entry_are_unfolded() {
        use crate::model::{Item, MapElement};
        let mut s = fixtures::maps();
        let state = |s: &AppState| match &s.mode {
            Mode::Session(w) => match &w.view().transcript[0] {
                Item::Turn { attached, .. } => attached
                    .iter()
                    .map(|a| match a {
                        Item::MindMap(e) => (e.open, e.focus),
                        Item::Flowchart(e) => (e.open, e.focus),
                        _ => (None, None),
                    })
                    .collect::<Vec<_>>(),
                _ => unreachable!(),
            },
            _ => unreachable!(),
        };
        let Mode::Session(w) = &mut s.mode else { unreachable!() };
        // The mind map's #137 opens and folds the flowchart's ticket.
        toggle_map_part(w, 0, Some(2), MapElement::Entry(137));
        let st = state(&s);
        assert_eq!(st[2], (Some(MapElement::Entry(137)), Some(137)));
        assert!(st[0].0.is_none() && st[1].0.is_none(), "every other ticket folded: {st:?}");
        // d1 has two entries: opening it shows the first, a click on the other's header moves
        // the focus and keeps the ticket open.
        let Mode::Session(w) = &mut s.mode else { unreachable!() };
        toggle_map_part(w, 0, Some(0), MapElement::Node(2));
        assert_eq!(state(&s)[0], (Some(MapElement::Node(2)), Some(137)));
        let Mode::Session(w) = &mut s.mode else { unreachable!() };
        toggle_map_part(w, 0, Some(0), MapElement::Entry(131));
        assert_eq!(state(&s)[0], (Some(MapElement::Node(2)), Some(131)), "the other entry unfolds, the first folds");
    }

    #[test]
    fn clicking_a_journal_ref_unfolds_and_folds_its_ticket() {
        use crate::model::{Item, MapElement};
        let mut s = fixtures::maps();
        let at = |s: &AppState| match &s.mode {
            Mode::Session(w) => match &w.view().transcript[0] {
                Item::Turn { attached, .. } => match &attached[2] {
                    Item::MindMap(e) => e.open,
                    _ => unreachable!(),
                },
                _ => unreachable!(),
            },
            _ => unreachable!(),
        };
        assert_eq!(at(&s), None, "the fixture keeps the mind map folded");
        if let Mode::Session(w) = &mut s.mode {
            toggle_map_part(w, 0, Some(2), MapElement::Entry(137));
        }
        assert_eq!(at(&s), Some(MapElement::Entry(137)), "a click unfolds #137");
        if let Mode::Session(w) = &mut s.mode {
            toggle_map_part(w, 0, Some(2), MapElement::Entry(137));
        }
        assert_eq!(at(&s), None, "a second click folds it");
        if let Mode::Session(w) = &mut s.mode {
            toggle_map_part(w, 0, Some(2), MapElement::Node(5));
        }
        assert_eq!(at(&s), Some(MapElement::Node(5)));
        key(&mut s, Key::PageUp);
        if let Mode::Session(w) = &s.mode {
            assert_eq!(w.view().scroll, 10);
        }
        key(&mut s, Key::End);
        if let Mode::Session(w) = &s.mode {
            assert_eq!(w.view().scroll, 0);
        }
    }

    #[test]
    fn ctrl_o_folds_and_unfolds_the_newest_finished_reasoning() {
        use crate::model::Item;
        let mut s = crate::fixtures::reasoning();
        let expanded = |s: &AppState, turn: usize| {
            let Mode::Session(w) = &s.mode else { panic!() };
            let Item::Turn { attached, .. } = &w.view().transcript[turn] else { panic!() };
            attached.iter().find_map(|a| if let Item::Thinking(v) = a { Some(v.expanded) } else { None }).unwrap()
        };
        assert!(!expanded(&s, 1));
        key(&mut s, Key::Ctrl('o'));
        assert!(expanded(&s, 1), "the newest finished one; the live one stays as it is");
        assert!(expanded(&s, 0), "the older one is untouched");
        key(&mut s, Key::Ctrl('o'));
        assert!(!expanded(&s, 1));
    }

    #[test]
    fn ctrl_c_stops_a_run_and_quits_only_when_meant() {
        use std::time::{Duration, Instant};
        let start = Instant::now();
        let mut idle = None;
        let mut s = crate::fixtures::welcome();
        let Mode::Session(w) = &mut s.mode else { unreachable!() };
        w.live = true;
        w.view_mut().generating = true;
        assert_eq!(interrupt(&mut s, &mut idle, start), Outcome::Stay, "a run: it stops, the window stays");
        assert_eq!(interrupt(&mut s, &mut idle, start), Outcome::Stay, "pressed again during the run: still stays");
        let Mode::Session(w) = &mut s.mode else { unreachable!() };
        assert_eq!(w.outbox.iter().filter(|o| matches!(o, crate::model::Outgoing::Stop { .. })).count(), 2);
        assert!(idle.is_none(), "stopping a run is no step towards quitting");
        w.view_mut().generating = false;
        assert_eq!(interrupt(&mut s, &mut idle, start), Outcome::Stay, "idle: it asks");
        let Mode::Session(w) = &s.mode else { unreachable!() };
        assert!(w.toast.as_ref().is_some_and(|t| t.text.contains("again")));
        assert_eq!(interrupt(&mut s, &mut idle, start + Duration::from_secs(3)), Outcome::Stay, "too late: it asks again");
        // In time: it asks how to leave (CON-181), and the choice quits.
        assert_eq!(interrupt(&mut s, &mut idle, start + Duration::from_secs(4)), Outcome::Stay, "in time: the exit dialog");
        let Mode::Session(w) = &mut s.mode else { unreachable!() };
        assert!(matches!(w.overlay, Some(crate::model::Overlay::Leave(_))));
        assert_eq!(crate::overlay::key(w, Key::Char('1')), Some(Outcome::Quit), "stop chosen: it quits");
        let Mode::Session(w) = &mut s.mode else { unreachable!() };
        w.on_exit = Some("finish-work".into());
        interrupt(&mut s, &mut idle, start + Duration::from_secs(10));
        assert_eq!(interrupt(&mut s, &mut idle, start + Duration::from_secs(11)), Outcome::Quit, "'On exit' set: it quits at once");
        let mut page = crate::fixtures::splash();
        assert_eq!(interrupt(&mut page, &mut None, start), Outcome::Quit, "no session: it quits at once");
    }

    /// journal#2503: an `ask_user` card visible while `generating == true` (e.g. during an `agy`
    /// auto-compaction mid-turn) must still handle `Up`/`Down`/`1..9`/`Enter` and queue the
    /// selected option label rather than falling through to CON-199 composer history recall.
    #[test]
    fn an_open_question_takes_up_down_and_enter_even_while_generating() {
        use crate::model::{Item, Outgoing, Role};
        let mut s = crate::fixtures::welcome();
        let Mode::Session(w) = &mut s.mode else { unreachable!() };
        w.live = true;
        w.view_mut().generating = true;
        w.view_mut().transcript.push(Item::Turn {
            role: Role::User,
            time: "12:00".into(),
            lines: vec!["earlier prompt message that must NOT be recalled".into()],
            attached: vec![],
        });
        w.view_mut().question = Some((
            harness_api::question::Question {
                text: "Which storage backend?".into(),
                options: vec![
                    harness_api::question::QuestionOption { label: "PostgreSQL".into(), description: Some("SQL".into()) },
                    harness_api::question::QuestionOption { label: "Neo4j 5".into(), description: Some("Graph".into()) },
                    harness_api::question::QuestionOption { label: "PostgreSQL + Neo4j 5".into(), description: Some("Both".into()) },
                ],
            },
            0,
        ));

        // Up wraps cursor from 0 -> 2 (option 3), without recalling composer history!
        key(&mut s, Key::Up);
        let Mode::Session(w) = &s.mode else { unreachable!() };
        assert!(w.view().composer.text.is_empty(), "Up must navigate question options, not CON-199 history");
        assert_eq!(w.view().question.as_ref().map(|(_, c)| *c), Some(2));

        // Enter submits option 3, queues it during generating, and clears `v.question`.
        key(&mut s, Key::Enter);
        let Mode::Session(w) = &s.mode else { unreachable!() };
        assert!(w.view().question.is_none(), "answered question card is dismissed immediately");
        assert_eq!(w.view().queued, vec![harness_api::PendingMessage::from("PostgreSQL + Neo4j 5".to_string())]);
        assert!(
            w.outbox.iter().any(|o| matches!(o, Outgoing::Prompt { text, .. } if text == "PostgreSQL + Neo4j 5")),
            "{:?}",
            w.outbox
        );
    }
}
