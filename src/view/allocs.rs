use std::cmp::Reverse;

use ratatui::{layout::Rect, style::Stylize, text::Line, widgets::Paragraph, Frame};

use super::{
    app::{Data, Pane},
    util,
};
use crate::model::{
    symbolize::Symbolizer,
    types::{AllocationId, Profile, Time},
};

/**
 * Allocation list.
 * */

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub enum Sort {
    #[default]
    Time,
    Size,
    Lifetime,
}

impl Sort {
    pub const ALL: [Sort; 3] = [Sort::Time, Sort::Size, Sort::Lifetime];

    pub fn index(self) -> usize {
        match self {
            Sort::Time => 0,
            Sort::Size => 1,
            Sort::Lifetime => 2,
        }
    }

    pub fn next(self) -> Self {
        match self {
            Sort::Time => Sort::Size,
            Sort::Size => Sort::Lifetime,
            Sort::Lifetime => Sort::Time,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Sort::Time => "time",
            Sort::Size => "size",
            Sort::Lifetime => "lifetime",
        }
    }
}

pub fn collect(profile: &Profile) -> [Vec<AllocationId>; 3] {
    let end = profile
        .epochs
        .last()
        .map(|e| e.t_end)
        .into_iter()
        .chain(
            profile
                .allocations
                .iter()
                .flat_map(|a| std::iter::once(a.t_allocated).chain(a.t_freed)),
        )
        .max()
        .unwrap_or(Time(0));

    let base: Vec<AllocationId> = (0..profile.allocations.len()).collect();
    Sort::ALL.map(|by| {
        let mut ids = base.clone();
        match by {
            Sort::Time => {}
            Sort::Size => ids.sort_unstable_by_key(|&id| {
                let a = &profile.allocations[id];
                (Reverse(a.bound - a.base), id)
            }),
            Sort::Lifetime => ids.sort_unstable_by_key(|&id| {
                let a = &profile.allocations[id];
                let dur = a.t_freed.unwrap_or(end).0.saturating_sub(a.t_allocated.0);
                (Reverse(dur), Reverse(a.bound - a.base), id)
            }),
        }
        ids
    })
}

pub fn header() -> String {
    format!(
        "{:<10} {:>10} {:>10} {:>11}  caller",
        "#", "allocated", "freed", "size"
    )
}

pub fn row(profile: &Profile, sym: Option<&Symbolizer>, id: AllocationId) -> String {
    let a = &profile.allocations[id];
    let freed = a.t_freed.map_or("live".into(), |t| util::time(profile, t));
    let caller = sym.map_or(String::new(), |s| format!("  {}", util::site(s, a.caller)));
    let realloc = a
        .realloc_of
        .map_or(String::new(), |r| format!("  realloc of #{r}"));
    format!(
        "#{id:<9} {:>10} {:>10} {:>11}{caller}{realloc}",
        util::time(profile, a.t_allocated),
        freed,
        util::size(a.bound - a.base),
    )
}

pub fn draw(
    f: &mut Frame,
    area: Rect,
    data: &Data,
    pane: &mut Pane,
    focused: bool,
    split: bool,
    empty_prompt: Option<&str>,
) {
    let list = data.allocs(pane.alloc_sort);
    let n = list.len();
    let block = util::pane_block(
        Some(format!(
            " allocations ({n}) · by {} ",
            pane.alloc_sort.label()
        )),
        focused,
        split,
    );
    let inner = block.inner(area);
    f.render_widget(block, area);
    if n == 0 || inner.height < 2 {
        pane.allocs_area = Rect::default();
        let msg = if n == 0 {
            empty_prompt.unwrap_or("no allocations")
        } else {
            "no allocations"
        };
        f.render_widget(Paragraph::new(msg), inner);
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
    for i in pane.allocs.visible(n) {
        let line = Line::raw(format!("  {}", row(data.profile(), Some(&data.sym), list[i])));
        lines.push(if i == pane.allocs.cursor {
            line.reversed()
        } else {
            line
        });
    }
    f.render_widget(Paragraph::new(lines), inner);
}
