mod allocs;
mod app;
mod detail;
mod heatmap;
mod sites;
mod util;

use std::{io::stdout, panic, time::Duration};

use anyhow::Result;
use ratatui::{
    crossterm::{
        event::{self, DisableMouseCapture, EnableMouseCapture, Event},
        execute,
    },
    layout::{Constraint, Layout, Rect},
    style::{Style, Stylize},
    text::Line,
    widgets::{Block, Clear, Paragraph, Tabs},
    DefaultTerminal, Frame,
};

use crate::collect::{Collector, StopReason};
use app::{App, Pending, Tab};

const POLL_INTERVAL: Duration = Duration::from_millis(200);

/**
 * Interactive viewer.
 * */

pub fn show(collector: Collector) -> Result<()> {
    let mut app = App::new(collector);
    app.poll();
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
    let mut dirty = true;
    while !app.quit {
        if dirty {
            terminal.draw(|f| draw(f, app))?;
            dirty = false;
        }
        if event::poll(POLL_INTERVAL)? {
            match event::read()? {
                Event::Key(k) => {
                    app.key(k);
                    dirty = true;
                }
                Event::Mouse(m) => {
                    app.mouse(m);
                    dirty = true;
                }
                Event::Resize(_, _) => {
                    dirty = true;
                }
                _ => {}
            }
        }
        if app.poll() {
            dirty = true;
        }
    }
    Ok(())
}

fn status_line(app: &App) -> Line<'static> {
    let state = match &app.stop_reason {
        None => "live".into(),
        Some(StopReason::Exited) => "exited".into(),
        Some(StopReason::Duration) => "done".into(),
        Some(StopReason::Detached) => "detached".into(),
        Some(StopReason::BufferFull) => "buffer full".into(),
        Some(StopReason::Error(msg)) => format!("error: {msg}"),
    };
    let pending = if app.pending_epochs > 0 {
        format!(" (+{} new)", app.pending_epochs)
    } else {
        String::new()
    };
    Line::raw(format!("{state}{pending} | {}", app.summary)).dark_gray()
}

fn draw(f: &mut Frame, app: &mut App) {
    let [top, body, bottom] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Fill(1),
        Constraint::Length(1),
    ])
    .areas(f.area());

    let status = status_line(app);
    let [tabs, right] = Layout::horizontal([
        Constraint::Fill(1),
        Constraint::Length(status.width() as u16),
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
    f.render_widget(status, right);

    let split = app.panes.len() > 1;
    let empty_prompt = app.empty_prompt();
    let areas = Layout::horizontal(vec![Constraint::Fill(1); app.panes.len()]).split(body);
    let data = &app.data;
    for (i, (pane, &area)) in app.panes.iter_mut().zip(areas.iter()).enumerate() {
        pane.area = area;
        let focused = i == app.focus;
        if !pane.stack.is_empty() {
            detail::draw(f, area, data, pane, focused, split);
        } else {
            match pane.tab {
                Tab::Heatmap => heatmap::draw(f, area, data, pane, focused, split, empty_prompt),
                Tab::Allocs => allocs::draw(f, area, data, pane, focused, split, empty_prompt),
                Tab::Sites => sites::draw(f, area, data, pane, focused, split, empty_prompt),
            }
        }
    }

    // breadcrumb and hints
    let hint_line = match app.pending {
        Some(Pending::Go) => Line::raw("g… ").dark_gray(),
        Some(Pending::ConfirmQuit) => Line::raw("quit? [y/N] ").yellow().bold(),
        Some(Pending::ConfirmDetach) => Line::raw("detach collector? [y/N] ").yellow().bold(),
        None if app.stop_reason.is_none() => {
            Line::raw("refresh: r · detach: d · help: ? ").dark_gray()
        }
        None if app.pending_epochs > 0 => Line::raw("refresh: r · help: ? ").dark_gray(),
        None => Line::raw("help: ? ").dark_gray(),
    };

    let [path, right] = Layout::horizontal([
        Constraint::Fill(1),
        Constraint::Length(hint_line.width() as u16),
    ])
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
    f.render_widget(hint_line, right);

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
    ("r", "refresh from collector"),
    ("d", "detach collector"),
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
