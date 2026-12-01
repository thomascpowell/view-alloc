use std::ops::Range;

use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Style, Stylize},
    text::{Line, Span},
    widgets::{Block, Paragraph},
};

use super::{
    app::{App, Scroll},
    util,
};
use crate::model::types::{EpochId, PAGE_SIZE, Page, PageId, PageStatus, Profile};

/**
 * Pages x Time heatmap.
 * */

// address label column
const LABEL: u16 = 16;

// mapped, but never resident
const ABSENT: (char, Color) = ('×', Color::DarkGray);

const RAMP: [(char, Color); 5] = [
    ('·', Color::DarkGray),
    ('░', Color::Blue),
    ('▒', Color::Cyan),
    ('▓', Color::Yellow),
    ('█', Color::Red),
];

#[derive(Default, Clone, Copy, Debug, PartialEq)]
pub struct Tally {
    pub hot: usize,
    pub cold: usize,
    pub not_resident: usize,
    pub unmapped: usize,
}

impl Tally {
    pub fn of(profile: &Profile, pages: &[PageId], epochs: Range<EpochId>) -> Self {
        let pages: Vec<_> = pages.iter().map(|id| profile.pages.get(id)).collect();
        Tally::of_pages(&pages, epochs)
    }

    pub fn of_pages(pages: &[Option<&Page>], epochs: Range<EpochId>) -> Self {
        let mut t = Tally::default();
        for &page in pages {
            t.add(page, epochs.clone());
        }
        t
    }

    pub fn add(&mut self, page: Option<&Page>, epochs: Range<EpochId>) {
        let sampled = page.map_or(<&[PageStatus]>::default(), |p| {
            let start = epochs.start.max(p.first_epoch) - p.first_epoch;
            let end = epochs
                .end
                .saturating_sub(p.first_epoch)
                .min(p.statuses.len());
            p.statuses.get(start..end).unwrap_or(&[])
        });
        for status in sampled {
            match status {
                PageStatus::Hot => self.hot += 1,
                PageStatus::Cold => self.cold += 1,
                PageStatus::NotResident => self.not_resident += 1,
                PageStatus::Unmapped => self.unmapped += 1,
            }
        }
        self.unmapped += epochs.len() - sampled.len();
    }

    pub fn mapped(&self) -> usize {
        self.hot + self.cold + self.not_resident
    }

    pub fn span(&self) -> Span<'static> {
        let (c, color) = match self.mapped() {
            0 => (' ', Color::Reset),
            _ if self.hot + self.cold == 0 => ABSENT,
            mapped => RAMP[(self.hot * (RAMP.len() - 1)).div_ceil(mapped)],
        };
        Span::styled(c.to_string(), Style::new().fg(color))
    }

    pub fn summary(&self) -> String {
        format!(
            "hot {} · cold {} · not resident {} · unmapped {}",
            self.hot, self.cold, self.not_resident, self.unmapped
        )
    }
}

// one page over a range of epochs
pub fn strip(
    profile: &Profile,
    page: PageId,
    epochs: Range<EpochId>,
    width: usize,
) -> Vec<Span<'static>> {
    let per = epochs.len().div_ceil(width.max(1)).max(1);
    let page = [profile.pages.get(&page)];
    epochs
        .clone()
        .step_by(per)
        .map(|s| Tally::of_pages(&page, s..(s + per).min(epochs.end)).span())
        .collect()
}

pub struct Heat {
    pub rows: Scroll,
    pub cols: Scroll,
    // pages per row
    pub ppr: Scale,
    // epochs per column
    pub epc: Scale,
    // in effect at the last draw
    pub ppr_eff: usize,
    pub epc_eff: usize,
    // grid area at the last draw (excluding labels)
    pub area: Rect,
    // visible cells and the (scale, window) they were computed for
    cache: Option<(GridKey, Vec<Vec<Span<'static>>>)>,
}

type GridKey = (usize, usize, Range<usize>, Range<usize>);

impl Default for Heat {
    fn default() -> Self {
        Heat {
            rows: Scroll::default(),
            cols: Scroll::default(),
            ppr: Scale::Fit,
            epc: Scale::Fit,
            ppr_eff: 1,
            epc_eff: 1,
            area: Rect::default(),
            cache: None,
        }
    }
}

// items (pages or epochs) per cell
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub enum Scale {
    #[default]
    Fit,
    Fixed(usize),
}

impl Scale {
    fn resolve(self, total: usize, view: u16) -> usize {
        match self {
            Scale::Fit => total.div_ceil(view.max(1) as usize).max(1),
            Scale::Fixed(n) => n,
        }
    }
}

impl Heat {
    pub fn dims(&self, total_pages: usize, total_epochs: usize) -> (usize, usize) {
        (
            total_pages.div_ceil(self.ppr_eff),
            total_epochs.div_ceil(self.epc_eff),
        )
    }

    // page row indices and epochs under (row, col)
    pub fn ranges(
        &self,
        row: usize,
        col: usize,
        total_pages: usize,
        total_epochs: usize,
    ) -> (Range<usize>, Range<EpochId>) {
        let (ppr, epc) = (self.ppr_eff, self.epc_eff);
        (
            row * ppr..((row + 1) * ppr).min(total_pages),
            col * epc..((col + 1) * epc).min(total_epochs),
        )
    }

    // glyphs for the visible cells
    fn cells(
        &self,
        profile: &Profile,
        pages: &[PageId],
        nrows: usize,
        ncols: usize,
    ) -> Vec<Vec<Span<'static>>> {
        self.rows
            .visible(nrows)
            .map(|r| self.row(profile, pages, r, ncols))
            .collect()
    }

    fn row(
        &self,
        profile: &Profile,
        pages: &[PageId],
        r: usize,
        ncols: usize,
    ) -> Vec<Span<'static>> {
        let (n, m) = (pages.len(), profile.epochs.len());
        let (rows, _) = self.ranges(r, 0, n, m);
        let refs: Vec<_> = pages[rows].iter().map(|id| profile.pages.get(id)).collect();
        self.cols
            .visible(ncols)
            .map(|c| Tally::of_pages(&refs, self.ranges(r, c, n, m).1).span())
            .collect()
    }

    pub fn cursor(
        &self,
        total_pages: usize,
        total_epochs: usize,
    ) -> (Range<usize>, Range<EpochId>) {
        self.ranges(
            self.rows.cursor,
            self.cols.cursor,
            total_pages,
            total_epochs,
        )
    }

    pub fn rescale(&mut self, ppr: Scale, epc: Scale, total_pages: usize, total_epochs: usize) {
        (self.ppr, self.epc) = (ppr, epc);
        if !self.area.is_empty() {
            self.apply(total_pages, total_epochs);
        }
    }

    // resolve the scales for the current area, keeping the cursor on the same items
    fn apply(&mut self, total_pages: usize, total_epochs: usize) {
        let ppr_new = self.ppr.resolve(total_pages, self.area.height);
        let epc_new = self.epc.resolve(total_epochs, self.area.width);
        let remap = |s: &mut Scroll, old: usize, new: usize| {
            s.cursor = s.cursor * old / new;
            s.offset = s.offset * old / new;
        };
        remap(&mut self.rows, self.ppr_eff, ppr_new);
        remap(&mut self.cols, self.epc_eff, epc_new);
        (self.ppr_eff, self.epc_eff) = (ppr_new, epc_new);
    }
}

pub fn draw(f: &mut Frame, area: Rect, app: &mut App) {
    let block = Block::bordered().title(format!(" pages ({}) ", app.pages.len()));
    let inner = block.inner(area);
    f.render_widget(block, area);

    let profile = app.profile;
    let pages = &app.pages;
    let heat = &mut app.heat;
    let (n, m) = (pages.len(), profile.epochs.len());
    if n == 0 || m == 0 || inner.width <= LABEL || inner.height < 2 {
        heat.area = Rect::default();
        f.render_widget(Paragraph::new("no samples"), inner);
        return;
    }

    let grid = Rect {
        x: inner.x + LABEL,
        y: inner.y,
        width: inner.width - LABEL,
        height: inner.height - 1,
    };
    heat.area = grid;
    heat.apply(n, m);
    let (nrows, ncols) = heat.dims(n, m);
    heat.rows.fit(grid.height as usize, nrows);
    heat.cols.fit(grid.width as usize, ncols);

    let key: GridKey = (
        heat.ppr_eff,
        heat.epc_eff,
        heat.rows.visible(nrows),
        heat.cols.visible(ncols),
    );
    let first_draw = heat.cache.is_none();
    let moved = heat.cache.as_ref().is_some_and(|(k, _)| *k != key);

    if first_draw || moved {
        heat.cache = Some((key, heat.cells(profile, pages, nrows, ncols)));
    }
    let cells = &heat.cache.as_ref().expect("filled above").1;

    let mut lines = Vec::with_capacity(grid.height as usize + 1);
    for (r, row) in heat.rows.visible(nrows).zip(cells) {
        let label = util::addr(pages[r * heat.ppr_eff] * PAGE_SIZE);
        let mut spans = vec![Span::raw(format!("{label:>14}  ")).dark_gray()];
        spans.extend(row.iter().cloned());
        if r == heat.rows.cursor {
            let c = 1 + heat.cols.cursor - heat.cols.offset;
            spans[c] = spans[c].clone().reversed();
        }
        lines.push(Line::from(spans));
    }

    let (rows, epochs) = heat.cursor(n, m);
    let (t_start, _) = util::window(profile, &epochs);
    lines.push(
        Line::raw(format!(
            "{:>14}  {} page/row · {} epoch/col · cursor {} (+{}) × epoch {} ({})",
            "",
            heat.ppr_eff,
            heat.epc_eff,
            util::addr(pages[rows.start] * PAGE_SIZE),
            rows.len(),
            util::epochs(&epochs),
            util::time(profile, t_start),
        ))
        .dark_gray(),
    );

    f.render_widget(Paragraph::new(lines), inner);
}
