use std::{cmp::Reverse, collections::HashMap};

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

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub enum Sort {
    #[default]
    Bytes,
    Hot,
    Allocs,
}

impl Sort {
    pub fn next(self) -> Self {
        match self {
            Sort::Bytes => Sort::Hot,
            Sort::Hot => Sort::Allocs,
            Sort::Allocs => Sort::Bytes,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Sort::Bytes => "total",
            Sort::Hot => "hot",
            Sort::Allocs => "allocs",
        }
    }
}

pub struct Site {
    pub caller: usize,
    pub allocations: usize,
    pub bytes: usize,
    pub hot: usize,
}

pub fn sort(sites: &mut [Site], by: Sort) {
    sites.sort_unstable_by_key(|s| {
        let primary = match by {
            Sort::Bytes => s.bytes,
            Sort::Hot => s.hot,
            Sort::Allocs => s.allocations,
        };
        (Reverse(primary), Reverse(s.bytes), s.caller)
    });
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
    sort(&mut sites, Sort::default());
    sites
}

fn header() -> String {
    format!("{:>8} {:>11} {:>8}  site", "allocs", "total", "hot")
}

fn row(app: &App, s: &Site) -> String {
    format!(
        "{:>8} {:>11} {:>8}  {}",
        s.allocations,
        util::size(s.bytes),
        s.hot,
        util::site(&app.sym, s.caller),
    )
}

pub fn draw(f: &mut Frame, area: Rect, app: &mut App) {
    let n = app.site_list.len();
    let block = Block::bordered().title(format!(" call sites ({n}) · by {} ", app.site_sort.label()));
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
