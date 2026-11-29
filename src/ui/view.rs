//! One frame: carve the window into tabs, sidebar, text and status line,
//! then draw whatever overlay is open on top.

use ratatui::{layout::Rect, Frame};

use super::{chrome, editor, overlay, picker};
use crate::app::{App, Focus, Overlay};

pub fn draw(app: &mut App, f: &mut Frame) {
    let area = f.area();
    app.lay.hits.clear();
    app.lay.rows.clear();
    app.lay.size = area;
    app.lay.text = Rect::default();
    app.cursor = None;
    app.more = false;
    f.buffer_mut().set_style(area, app.theme.base());
    if area.width < 20 || area.height < 4 {
        return;
    }
    app.refresh_outline();

    let status = Rect { x: area.x, y: area.bottom() - 1, width: area.width, height: 1 };
    let mut body = Rect { height: area.height - 1, ..area };
    if app.on_dashboard() {
        chrome::dashboard(app, f, body);
    } else {
        let side_w = if app.sidebar_visible() { app.state.sidebar_width.clamp(16, (area.width / 2).max(16)) } else { 0 };
        if !app.bufs.is_empty() {
            chrome::tabs(app, f, Rect { height: 1, ..body }, if side_w > 0 { side_w + 1 } else { 0 });
            body.y += 1;
            body.height -= 1;
        }
        if side_w > 0 {
            let w = side_w;
            // The sidebar starts level with the tab line when there is one.
            let up = body.y - area.y;
            chrome::sidebar(app, f, Rect { y: area.y, width: w + 1, height: body.height + up, ..body });
            body.x += w + 1;
            body.width -= w + 1;
        } else {
            app.lay.side = Rect::default();
            app.lay.tree = Rect::default();
            app.lay.outline = Rect::default();
            if app.focus != Focus::Editor && !app.bufs.is_empty() {
                app.focus = Focus::Editor;
            }
        }
        if app.bufs.is_empty() {
            let hint = "No file open.  Enter opens the selected file, Ctrl+P finds one, Ctrl+T starts a new one.";
            if body.height > 2 && body.width > 8 {
                f.buffer_mut().set_stringn(body.x + 3, body.y + 1, hint, body.width as usize - 4, app.theme.muted());
            }
        } else {
            editor::render(app, f, body);
        }
    }
    chrome::status(app, f, status);

    match &app.overlay {
        None => {}
        Some(Overlay::Cmdline(_)) => overlay::cmdline(app, f, status),
        Some(Overlay::Picker(_)) => picker::render(app, f, area),
        Some(Overlay::Menu(_)) => overlay::menu(app, f, area),
        Some(Overlay::Confirm(_)) => overlay::confirm(app, f, area),
        Some(Overlay::Prompt(_)) => overlay::prompt(app, f, area),
        Some(Overlay::Hints(_)) => overlay::hints(app, f, Rect { height: area.height - 1, ..area }),
        Some(Overlay::Help(_)) => overlay::help(app, f, area),
    }
    if let Some((x, y)) = app.cursor
        && x < area.right()
        && y < area.bottom()
    {
        f.set_cursor_position((x, y));
    }
}
