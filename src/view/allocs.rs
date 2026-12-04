use ratatui::{layout::Rect, style::Stylize, text::Line, widgets::Paragraph, Frame};

use super::{
    app::{Data, Pane},
    util,
};
use crate::model::{
    symbolize::Symbolizer,
    types::{AllocationId, Profile},
};

/**
 * Chronological allocation list.
 * */

pub fn header() -> String {
    format!(
        "{:<10} {:>10} {:>10} {:>11}  caller",
        "#", "allocated", "freed", "size"
    )
}

pub fn row(profile: &Profile, sym: &Symbolizer, id: AllocationId) -> String {
    let a = &profile.allocations[id];
    let freed = a.t_freed.map_or("live".into(), |t| util::time(profile, t));
    let realloc = a
        .realloc_of
        .map_or(String::new(), |r| format!("  realloc of #{r}"));
    format!(
        "#{id:<9} {:>10} {:>10} {:>11}  {}{realloc}",
        util::time(profile, a.t_allocated),
        freed,
        util::size(a.bound - a.base),
        util::site(sym, a.caller),
    )
}

pub fn draw(f: &mut Frame, area: Rect, data: &Data, pane: &mut Pane, focused: bool, split: bool) {
    let n = data.profile.allocations.len();
    let block = util::pane_block(Some(format!(" allocations ({n}) ")), focused, split);
    let inner = block.inner(area);
    f.render_widget(block, area);
    if n == 0 || inner.height < 2 {
        pane.allocs_area = Rect::default();
        f.render_widget(Paragraph::new("no allocations"), inner);
        return;
    }

    let rows = Rect {
        y: inner.y + 1,
        height: inner.height - 1,
        ..inner
    };
    pane.allocs_area = rows;
    pane.allocs.fit(rows.height as usize, n);

    let mut lines = vec![Line::raw(format!("  {}", header())).bold()];
    for id in pane.allocs.visible(n) {
        let line = Line::raw(format!("  {}", row(data.profile, &data.sym, id)));
        lines.push(if id == pane.allocs.cursor {
            line.reversed()
        } else {
            line
        });
    }
    f.render_widget(Paragraph::new(lines), inner);
}
