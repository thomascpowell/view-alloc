use std::{cmp::Reverse, collections::HashMap, ops::Range};

use ratatui::{layout::Rect, style::Stylize, text::Line, widgets::Paragraph, Frame};

use super::{
    app::{Data, Pane},
    util,
};
use crate::model::types::{PageStatus, Profile};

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
    pub const ALL: [Sort; 3] = [Sort::Bytes, Sort::Hot, Sort::Allocs];

    pub fn index(self) -> usize {
        match self {
            Sort::Bytes => 0,
            Sort::Hot => 1,
            Sort::Allocs => 2,
        }
    }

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

#[derive(Clone, Copy)]
pub struct Site {
    pub caller: usize,
    pub allocations: usize,
    pub bytes: usize,
    pub hot: usize,
}

fn sort(sites: &mut [Site], by: Sort) {
    sites.sort_unstable_by_key(|s| {
        let primary = match by {
            Sort::Bytes => s.bytes,
            Sort::Hot => s.hot,
            Sort::Allocs => s.allocations,
        };
        (Reverse(primary), Reverse(s.bytes), s.caller)
    });
}

pub fn collect(profile: &Profile) -> [Vec<Site>; 3] {
    let mut site_idx_by_caller: HashMap<usize, usize> = HashMap::new();
    let mut base: Vec<Site> = Vec::new();
    let mut alloc_info: Vec<(usize, Range<usize>)> = Vec::with_capacity(profile.allocations.len());

    for a in &profile.allocations {
        let idx = *site_idx_by_caller.entry(a.caller).or_insert_with(|| {
            let i = base.len();
            base.push(Site {
                caller: a.caller,
                allocations: 0,
                bytes: 0,
                hot: 0,
            });
            i
        });
        base[idx].allocations += 1;
        base[idx].bytes += a.bound - a.base;
        alloc_info.push((idx, util::lifetime(profile, a)));
    }

    // Count hot page-epochs per page with a single prefix sum instead of scanning per allocation.
    let mut prefix: Vec<usize> = Vec::new();
    for page in profile.pages.values() {
        if page.allocation_ids.is_empty() {
            continue;
        }
        prefix.clear();
        prefix.reserve(page.statuses.len() + 1);
        let mut acc = 0usize;
        prefix.push(0);
        for &s in &page.statuses {
            acc += usize::from(s == PageStatus::Hot);
            prefix.push(acc);
        }
        let len = page.statuses.len();
        for &alloc_id in &page.allocation_ids {
            let (site_idx, ref life) = alloc_info[alloc_id];
            let start = life.start.saturating_sub(page.first_epoch).min(len);
            let end = life.end.saturating_sub(page.first_epoch).min(len);
            if start < end {
                base[site_idx].hot += prefix[end] - prefix[start];
            }
        }
    }

    Sort::ALL.map(|by| {
        let mut sites = base.clone();
        sort(&mut sites, by);
        sites
    })
}

fn header() -> String {
    format!("{:>8} {:>11} {:>8}  site", "allocs", "total", "hot")
}

fn row(data: &Data, s: &Site) -> String {
    format!(
        "{:>8} {:>11} {:>8}  {}",
        s.allocations,
        util::size(s.bytes),
        s.hot,
        util::site(&data.sym, s.caller),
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
    let list = data.sites(pane.site_sort);
    let n = list.len();
    let block = util::pane_block(
        Some(format!(
            " call sites ({n}) · by {} ",
            pane.site_sort.label()
        )),
        focused,
        split,
    );
    let inner = block.inner(area);
    f.render_widget(block, area);
    if n == 0 || inner.height < 2 {
        pane.sites_area = Rect::default();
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
    pane.sites_area = rows;
    pane.sites.fit(rows.height as usize, n);

    let mut lines = vec![Line::raw(format!("  {}", header())).bold()];
    for i in pane.sites.visible(n) {
        let line = Line::raw(format!("  {}", row(data, &list[i])));
        lines.push(if i == pane.sites.cursor {
            line.reversed()
        } else {
            line
        });
    }
    f.render_widget(Paragraph::new(lines), inner);
}
