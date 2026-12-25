use std::ops::Range;

use ratatui::{
    layout::Rect,
    style::{Style, Stylize},
    text::Line,
    widgets::{Block, Paragraph},
    Frame,
};

use super::app::Scroll;
use crate::model::{
    symbolize::Symbolizer,
    types::{Allocation, EpochId, PageStatus, Profile, Time},
};

/**
 * Formatting and small queries shared by the views.
 * */

pub fn pane_block(title: Option<String>, focused: bool, split: bool) -> Block<'static> {
    let mut block = Block::bordered();
    if let Some(t) = title {
        let line = match (split, focused) {
            (true, true) => Line::raw(t).bold(),
            (true, false) => Line::raw(t).dark_gray(),
            (false, _) => Line::raw(t),
        };
        block = block.title(line);
    }
    if split && !focused {
        block = block.border_style(Style::new().dark_gray());
    }
    block
}

// draw a header and the visible rows, returns the area of the rows
pub fn draw_list(
    f: &mut Frame,
    area: Rect,
    header: &str,
    empty: &str,
    scroll: &mut Scroll,
    len: usize,
    row: impl Fn(usize) -> String,
) -> Rect {
    if len == 0 || area.height < 2 {
        f.render_widget(Paragraph::new(empty), area);
        return Rect::default();
    }
    let rows = Rect {
        y: area.y + 1,
        height: area.height - 1,
        ..area
    };
    scroll.fit(rows.height as usize, len);

    let mut lines = vec![Line::raw(format!("  {header}")).bold()];
    for i in scroll.visible(len) {
        let line = Line::raw(format!("  {}", row(i)));
        lines.push(if i == scroll.cursor {
            line.reversed()
        } else {
            line
        });
    }
    f.render_widget(Paragraph::new(lines), area);
    rows
}

// time relative to the start of the first epoch (or first allocation if no epochs)
pub fn time(profile: &Profile, t: Time) -> String {
    let t0 = profile
        .epochs
        .first()
        .map(|e| e.t_start)
        .or_else(|| profile.allocations.first().map(|a| a.t_allocated))
        .unwrap_or(t);
    let ns = t.0 as i128 - t0.0 as i128;
    let sign = if ns < 0 { '-' } else { '+' };
    format!("{sign}{:.4}s", ns.unsigned_abs() as f64 / 1e9)
}

pub fn size(bytes: usize) -> String {
    const UNITS: [&str; 4] = ["B", "KiB", "MiB", "GiB"];
    let mut v = bytes as f64;
    let mut unit = 0;
    while v >= 1024.0 && unit < UNITS.len() - 1 {
        v /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{v:.1} {}", UNITS[unit])
    }
}

pub fn addr(a: usize) -> String {
    format!("{a:#x}")
}

// caller address and its source location, if it resolves
pub fn site(sym: &Symbolizer, caller: usize) -> String {
    match sym.lookup(caller) {
        Some(loc) => format!("{} {}", addr(caller), loc.label),
        None => addr(caller),
    }
}

// "a–b" for a non-empty epoch range
pub fn epochs(r: &Range<EpochId>) -> String {
    match r.len() {
        0 => "none".into(),
        1 => format!("{}", r.start),
        _ => format!("{}–{}", r.start, r.end - 1),
    }
}

// [t_start, t_end) covered by a non-empty epoch range
pub fn window(profile: &Profile, r: &Range<EpochId>) -> (Time, Time) {
    (
        profile.epochs[r.start].t_start,
        profile.epochs[r.end - 1].t_end,
    )
}

// epoch containing t
pub fn epoch_at(profile: &Profile, t: Time) -> Option<EpochId> {
    let i = profile.epochs.partition_point(|e| e.t_end <= t);
    profile.epochs.get(i).filter(|e| e.t_start <= t).map(|_| i)
}

// epochs the allocation is live during
pub fn lifetime(profile: &Profile, a: &Allocation) -> Range<EpochId> {
    let epochs = &profile.epochs;
    let start = epochs.partition_point(|e| e.t_end <= a.t_allocated);
    let end = a
        .t_freed
        .map_or(epochs.len(), |t| epochs.partition_point(|e| e.t_start < t));
    start..end.max(start)
}

// hot (page, epoch) samples on the allocation's pages while it was live
pub fn hot_page_epochs(profile: &Profile, a: &Allocation) -> usize {
    let life = lifetime(profile, a);
    let (start, end) = a.page_range();
    (start..end)
        .filter_map(|id| profile.pages.get(&id))
        .map(|page| {
            page.statuses_in(life.clone())
                .iter()
                .filter(|&&s| s == PageStatus::Hot)
                .count()
        })
        .sum()
}
