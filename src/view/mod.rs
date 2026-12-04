mod allocs;
mod app;
mod detail;
mod heatmap;
mod sites;
mod util;

use std::{io::stdout, panic};

use anyhow::Result;
use ratatui::{
    DefaultTerminal, Frame,
    crossterm::{
        event::{self, DisableMouseCapture, EnableMouseCapture, Event},
        execute,
    },
    layout::{Constraint, Layout, Rect},
    style::{Style, Stylize},
    text::Line,
    widgets::{Block, Clear, Paragraph, Tabs},
};

use crate::model::types::Profile;
use app::{App, Tab};

/**
 * Interactive viewer.
 * */

pub fn show(profile: &Profile) -> Result<()> {
    let mut app = App::new(profile);
    let mut terminal = ratatui::init();

    let hook = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        let _ = execute!(stdout(), DisableMouseCapture);
        hook(info);
    }));

    let res = execute!(stdout(), EnableMouseCapture)
        .map_err(Into::into)
        .and_then(|_| run(&mut terminal, &mut app));

    let _ = execute!(stdout(), DisableMouseCapture);
    ratatui::restore();
    let _ = panic::take_hook();
    res
}

fn run(terminal: &mut DefaultTerminal, app: &mut App) -> Result<()> {
    while !app.quit {
        terminal.draw(|f| draw(f, app))?;
        match event::read()? {
            Event::Key(k) => app.key(k),
            Event::Mouse(m) => app.mouse(m),
            _ => {}
        }
    }
    Ok(())
}

fn draw(f: &mut Frame, app: &mut App) {
    let [top, body, bottom] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Fill(1),
        Constraint::Length(1),
    ])
    .areas(f.area());

    let [tabs, right] = Layout::horizontal([
        Constraint::Fill(1),
        Constraint::Length(app.summary.len() as u16),
    ])
    .areas(top);
    let selected = match app.pane().tab {
        Tab::Heatmap => 0,
        Tab::Allocs => 1,
        Tab::Sites => 2,
    };
    f.render_widget(
        Tabs::new(["heatmap [1]", "allocations [2]", "call sites [3]"])
            .select(selected)
            .highlight_style(Style::new().bold()),
        tabs,
    );
    f.render_widget(Line::raw(app.summary.as_str()).dark_gray(), right);

    let split = app.panes.len() > 1;
    let areas = Layout::horizontal(vec![Constraint::Fill(1); app.panes.len()]).split(body);
    let data = &app.data;
    for (i, (pane, &area)) in app.panes.iter_mut().zip(areas.iter()).enumerate() {
        pane.area = area;
        let focused = i == app.focus;
        if !pane.stack.is_empty() {
            detail::draw(f, area, data, pane, focused, split);
        } else {
            match pane.tab {
                Tab::Heatmap => heatmap::draw(f, area, data, pane, focused, split),
                Tab::Allocs => allocs::draw(f, area, data, pane, focused, split),
                Tab::Sites => sites::draw(f, area, data, pane, focused, split),
            }
        }
    }

    // breadcrumb and hints
    let hint = match app.pending {
        Some(c) => format!("{c}… "),
        None => "help: ?".into(),
    };

    let [path, right] =
        Layout::horizontal([Constraint::Fill(1), Constraint::Length(hint.len() as u16)])
            .areas(bottom);

    let crumbs = format!(" {} ", app.path().join(" › "));
    let room = path.width as usize;
    let crumbs = match crumbs.chars().count() {
        len if len > room && room > 2 => {
            let tail: String = crumbs.chars().skip(len + 2 - room).collect();
            format!(" …{tail}")
        }
        _ => crumbs,
    };
    f.render_widget(Line::raw(crumbs), path);
    f.render_widget(Line::raw(hint).dark_gray(), right);

    if app.help {
        help(f, body);
    }
}

const HELP: &[(&str, &str)] = &[
    ("hjkl, arrows", "move up, down, left, right"),
    ("gg, G, 0, $", "top, bottom, left, right"),
    ("C-d, C-u", "half page down, up"),
    ("C-f, C-b", "page down, up"),
    ("enter, click", "open"),
    ("esc", "back"),
    ("tab", "forward"),
    ("number keys", "switch tab"),
    ("v, x", "split pane, close pane"),
    ("H, L", "focus left, right pane"),
    ("+, -", "zoom time on heatmap"),
    (">, <", "zoom pages on heatmap"),
    ("=", "fit to screen on heatmap"),
    ("s", "cycle sort on allocations, call sites"),
    ("wheel", "scroll"),
    ("q", "quit"),
    ("?", "help"),
];

fn help(f: &mut Frame, area: Rect) {
    let mut lines: Vec<Line> = HELP
        .iter()
        .map(|(k, v)| Line::raw(format!(" {k:<14}{v}")))
        .collect();
    lines.push(Line::raw(""));
    lines.push(
        Line::raw(" heatmap: × = not resident, · = cold, color indicates fraction of samples hot")
            .dark_gray(),
    );

    let width = (lines.iter().map(Line::width).max().unwrap_or(0) as u16 + 3).min(area.width);
    let height = (lines.len() as u16 + 2).min(area.height);
    let rect = Rect {
        x: area.x + (area.width - width) / 2,
        y: area.y + (area.height - height) / 2,
        width,
        height,
    };
    f.render_widget(Clear, rect);
    f.render_widget(
        Paragraph::new(lines).block(Block::bordered().title(" keys ")),
        rect,
    );
}
