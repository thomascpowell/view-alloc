use std::collections::HashMap;

use ratatui::{
    Frame,
    layout::Rect,
    style::Stylize,
    text::Line,
    widgets::{Block, Paragraph},
};

use super::{app::App, util};
use crate::model::types::Profile;

/**
 * Call sites list.
 * */

pub struct Site {
    pub caller: usize,
    pub allocations: usize,
    pub bytes: usize,
    pub hot: usize,
}

pub fn collect(profile: &Profile) -> Vec<Site> {
    let mut by_caller: HashMap<usize, Site> = HashMap::new();
    for a in &profile.allocations {
        let s = by_caller.entry(a.caller).or_insert(Site {
            caller: a.caller,
            allocations: 0,
            bytes: 0,
            hot: 0,
        });
        s.allocations += 1;
        s.bytes += a.bound - a.base;
        s.hot += util::hot_page_epochs(profile, a);
    }
    let mut sites: Vec<Site> = by_caller.into_values().collect();
    sites.sort_unstable_by_key(|s| (std::cmp::Reverse(s.bytes), s.caller));
    sites
}

fn header() -> String {
    format!("{:>8} {:>11} {:>8}  site", "allocs", "total", "hot")
}

fn row(app: &App, s: &Site) -> String {
    let name = app
        .sym
        .lookup(s.caller)
        .map_or(String::new(), |l| format!(" {}", l.label));
    format!(
        "{:>8} {:>11} {:>8}  {}{name}",
        s.allocations,
        util::size(s.bytes),
        s.hot,
        util::addr(s.caller),
    )
}

pub fn draw(f: &mut Frame, area: Rect, app: &mut App) {
    let n = app.site_list.len();
    let block = Block::bordered().title(format!(" call sites ({n}) "));
    let inner = block.inner(area);
    f.render_widget(block, area);
    if n == 0 || inner.height < 2 {
        app.sites_area = Rect::default();
        f.render_widget(Paragraph::new("no allocations"), inner);
        return;
    }

    let rows = Rect {
        y: inner.y + 1,
        height: inner.height - 1,
        ..inner
    };
    app.sites_area = rows;
    app.sites.fit(rows.height as usize, n);

    let mut lines = vec![Line::raw(format!("  {}", header())).bold()];
    for i in app.sites.visible(n) {
        let line = Line::raw(format!("  {}", row(app, &app.site_list[i])));
        lines.push(if i == app.sites.cursor {
            line.reversed()
        } else {
            line
        });
    }
    f.render_widget(Paragraph::new(lines), inner);
}
