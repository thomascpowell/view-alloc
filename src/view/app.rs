use std::{ops::Range, rc::Rc};

use ratatui::{
    crossterm::event::{
        KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
    },
    layout::{Position, Rect},
};

use super::{
    allocs,
    detail::{self, DLine},
    heatmap::{Heat, Scale},
    sites::{self, Site},
    util,
};
use crate::{
    collect::{Collector, EpochBatch, StopReason},
    model::{
        builder::Builder,
        symbolize::Symbolizer,
        types::{AllocationId, EpochId, Event, PageId, Profile},
    },
};

/**
 * Viewer state and input handling.
 * */

const MIN_PANE_WIDTH: usize = 30;

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Heatmap,
    Allocs,
    Sites,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Cell {
        pages: Rc<[PageId]>,
        epochs: Range<EpochId>,
    },
    Page(PageId),
    Alloc(AllocationId),
    // caller address
    Site(usize),
}

// an open detail view
#[derive(Clone)]
pub struct Detail {
    pub target: Target,
    // epochs of the cell this was opened from
    pub context: Option<Range<EpochId>>,
    pub scroll: Scroll,
    // built lines and the width they were built for
    cache: Option<(usize, Rc<Vec<DLine>>)>,
}

// cursor within a list, and the window of it on screen
#[derive(Default, Clone, Debug)]
pub struct Scroll {
    pub cursor: usize,
    pub offset: usize,
    // visible length at the last draw
    pub view: usize,
}

impl Scroll {
    pub fn by(&mut self, delta: isize, len: usize) {
        self.cursor = self
            .cursor
            .saturating_add_signed(delta)
            .min(len.saturating_sub(1));
    }

    pub fn to(&mut self, i: usize, len: usize) {
        self.cursor = i.min(len.saturating_sub(1));
    }

    // clamp the cursor and scroll so it is visible
    pub fn fit(&mut self, view: usize, len: usize) {
        self.view = view;
        self.cursor = self.cursor.min(len.saturating_sub(1));
        if self.cursor < self.offset {
            self.offset = self.cursor;
        } else if view > 0 && self.cursor >= self.offset + view {
            self.offset = self.cursor + 1 - view;
        }
        self.offset = self.offset.min(len.saturating_sub(view));
    }

    pub fn visible(&self, len: usize) -> Range<usize> {
        self.offset.min(len)..(self.offset + self.view).min(len)
    }
}

#[derive(Clone, Copy, Debug)]
enum Motion {
    Down(usize),
    Up(usize),
    Left(usize),
    Right(usize),
    Top,
    Bottom,
    Start,
    End,
    HalfDown,
    HalfUp,
    PageDown,
    PageUp,
}

#[derive(Clone, Copy, Debug)]
enum Zoom {
    In,
    Out,
}

impl Zoom {
    fn step(self, cur: usize, max: usize) -> Scale {
        match self {
            Zoom::In => Scale::Fixed((cur / 2).max(1)),
            Zoom::Out => Scale::Fixed((cur * 2).min(max.max(1))),
        }
    }
}

fn vertical(s: &mut Scroll, m: Motion, len: usize) {
    let half = (s.view / 2).max(1) as isize;
    let page = s.view.max(1) as isize;
    match m {
        Motion::Down(n) => s.by(n as isize, len),
        Motion::Up(n) => s.by(-(n as isize), len),
        Motion::Top => s.to(0, len),
        Motion::Bottom => s.to(len.saturating_sub(1), len),
        Motion::HalfDown => s.by(half, len),
        Motion::HalfUp => s.by(-half, len),
        Motion::PageDown => s.by(page, len),
        Motion::PageUp => s.by(-page, len),
        Motion::Left(_) | Motion::Right(_) | Motion::Start | Motion::End => {}
    }
}

// shared profile data and derived tables
pub struct Data {
    builder: Builder,
    pub sym: Symbolizer,
    // sampled pages in address order (heatmap rows)
    pub pages: Vec<PageId>,
    // allocations pre-sorted for each allocs::Sort order
    alloc_lists: [Vec<AllocationId>; 3],
    // call sites pre-sorted for each sites::Sort order
    site_lists: [Vec<Site>; 3],
}

impl Data {
    pub fn new(initial_maps: String) -> Self {
        let sym = Symbolizer::new(&initial_maps);
        let builder = Builder::with_maps(initial_maps);
        Data {
            builder,
            sym,
            pages: Vec::new(),
            alloc_lists: Default::default(),
            site_lists: Default::default(),
        }
    }

    pub fn profile(&self) -> &Profile {
        self.builder.profile()
    }

    pub fn allocs(&self, sort: allocs::Sort) -> &[AllocationId] {
        &self.alloc_lists[sort.index()]
    }

    pub fn sites(&self, sort: sites::Sort) -> &[Site] {
        &self.site_lists[sort.index()]
    }

    fn ingest(
        &mut self,
        batches: Vec<EpochBatch>,
        final_tail: Option<(Vec<Event>, Option<String>)>,
    ) -> bool {
        if batches.is_empty() && final_tail.is_none() {
            return false;
        }
        let mut maps_changed = false;
        for batch in batches {
            if let Some(maps) = batch.maps {
                self.builder.set_maps(maps);
                maps_changed = true;
            }
            self.builder
                .epoch(batch.t_start, batch.t_end, batch.events, batch.statuses);
        }
        if let Some((events, maps)) = final_tail {
            if let Some(maps) = maps {
                self.builder.set_maps(maps);
                maps_changed = true;
            }
            if !events.is_empty() {
                self.builder.drain_events(events);
            }
        }
        if maps_changed {
            self.sym.update_maps(&self.builder.profile().maps);
        }
        self.rebuild();
        true
    }

    fn rebuild(&mut self) {
        let profile = self.builder.profile();
        self.pages = profile.pages.keys().copied().collect();
        self.pages.sort_unstable();
        self.alloc_lists = allocs::collect(profile);
        self.site_lists = sites::collect(profile);
    }
}

// per-pane view and navigation state
#[derive(Default, Clone)]
pub struct Pane {
    pub tab: Tab,
    pub heat: Heat,
    pub alloc_sort: allocs::Sort,
    pub allocs: Scroll,
    pub site_sort: sites::Sort,
    pub sites: Scroll,
    // detail views over the current tab, top is shown
    pub stack: Vec<Detail>,
    forward: Vec<Detail>,
    // areas at the last draw, for sizing and mouse hits
    pub area: Rect,
    pub allocs_area: Rect,
    pub sites_area: Rect,
    pub detail_area: Rect,
}

impl Pane {
    pub fn invalidate(&mut self) {
        self.heat.clear_cache();
        for d in self.stack.iter_mut().chain(self.forward.iter_mut()) {
            d.cache = None;
        }
    }

    // lines of the top detail view, built at most once per width
    pub fn lines(&mut self, data: &Data) -> Rc<Vec<DLine>> {
        let width = self.area.width.saturating_sub(2) as usize;
        let Some(top) = self.stack.last() else {
            return Rc::default();
        };
        if let Some((w, lines)) = &top.cache
            && *w == width
        {
            return lines.clone();
        }
        let lines = Rc::new(detail::build(data, top, width));
        if let Some(top) = self.stack.last_mut() {
            top.cache = Some((width, lines.clone()));
        }
        lines
    }

    fn switch(&mut self, tab: Tab) {
        self.tab = tab;
        self.stack.clear();
        self.forward.clear();
    }

    fn motion(&mut self, data: &Data, m: Motion) {
        if !self.stack.is_empty() {
            let lines = self.lines(data);
            let s = &mut self.stack.last_mut().expect("non-empty").scroll;
            let link = |i: &usize| lines[*i].link.is_some();
            let hop = match m {
                Motion::Down(1) => (s.cursor + 1..lines.len()).find(link),
                Motion::Up(1) => (0..s.cursor).rev().find(link),
                _ => None,
            };
            match hop {
                Some(i) => s.to(i, lines.len()),
                None => vertical(s, m, lines.len()),
            }
            return;
        }
        match self.tab {
            Tab::Allocs => vertical(&mut self.allocs, m, data.allocs(self.alloc_sort).len()),
            Tab::Sites => vertical(&mut self.sites, m, data.sites(self.site_sort).len()),
            Tab::Heatmap => {
                let (nrows, ncols) = self
                    .heat
                    .dims(data.pages.len(), data.profile().epochs.len());
                let cols = &mut self.heat.cols;
                match m {
                    Motion::Left(n) => cols.by(-(n as isize), ncols),
                    Motion::Right(n) => cols.by(n as isize, ncols),
                    Motion::Start => cols.to(0, ncols),
                    Motion::End => cols.to(ncols.saturating_sub(1), ncols),
                    _ => vertical(&mut self.heat.rows, m, nrows),
                }
            }
        }
    }

    fn zoom_pages(&mut self, data: &Data, z: Zoom) {
        if self.tab != Tab::Heatmap || !self.stack.is_empty() {
            return;
        }
        let (n, m) = (data.pages.len(), data.profile().epochs.len());
        let ppr = z.step(self.heat.ppr_eff, n);
        self.heat.rescale(ppr, self.heat.epc, n, m);
    }

    fn zoom_epochs(&mut self, data: &Data, z: Zoom) {
        if self.tab != Tab::Heatmap || !self.stack.is_empty() {
            return;
        }
        let (n, m) = (data.pages.len(), data.profile().epochs.len());
        let epc = z.step(self.heat.epc_eff, m);
        self.heat.rescale(self.heat.ppr, epc, n, m);
    }

    fn fit(&mut self, data: &Data) {
        if self.tab == Tab::Heatmap && self.stack.is_empty() {
            self.heat.rescale(
                Scale::Fit,
                Scale::Fit,
                data.pages.len(),
                data.profile().epochs.len(),
            );
        }
    }

    fn cycle_sort(&mut self, data: &Data) {
        if !self.stack.is_empty() {
            return;
        }
        match self.tab {
            Tab::Allocs => {
                self.alloc_sort = self.alloc_sort.next();
                self.allocs.to(0, data.allocs(self.alloc_sort).len());
            }
            Tab::Sites => {
                self.site_sort = self.site_sort.next();
                self.sites.to(0, data.sites(self.site_sort).len());
            }
            Tab::Heatmap => {}
        }
    }

    // select whatever is under pos and open it
    fn click(&mut self, data: &Data, pos: Position) {
        if !self.stack.is_empty() {
            if self.detail_area.contains(pos) {
                let len = self.lines(data).len();
                let area = self.detail_area;
                let s = &mut self.stack.last_mut().expect("non-empty").scroll;
                let i = s.offset + (pos.y - area.y) as usize;
                if i < len {
                    s.to(i, len);
                    self.open(data);
                }
            }
            return;
        }

        match self.tab {
            Tab::Heatmap if self.heat.area.contains(pos) => {
                let (nrows, ncols) = self
                    .heat
                    .dims(data.pages.len(), data.profile().epochs.len());
                let (r, c) = (
                    self.heat.rows.offset + (pos.y - self.heat.area.y) as usize,
                    self.heat.cols.offset + (pos.x - self.heat.area.x) as usize,
                );
                if r < nrows && c < ncols {
                    self.heat.rows.to(r, nrows);
                    self.heat.cols.to(c, ncols);
                    self.open(data);
                }
            }
            Tab::Allocs if self.allocs_area.contains(pos) => {
                let n = data.allocs(self.alloc_sort).len();
                let i = self.allocs.offset + (pos.y - self.allocs_area.y) as usize;
                if i < n {
                    self.allocs.to(i, n);
                    self.open(data);
                }
            }
            Tab::Sites if self.sites_area.contains(pos) => {
                let n = data.sites(self.site_sort).len();
                let i = self.sites.offset + (pos.y - self.sites_area.y) as usize;
                if i < n {
                    self.sites.to(i, n);
                    self.open(data);
                }
            }
            _ => {}
        }
    }

    fn open(&mut self, data: &Data) {
        let (target, context) = if !self.stack.is_empty() {
            let lines = self.lines(data);
            let top = self.stack.last().expect("non-empty");
            let Some(target) = lines.get(top.scroll.cursor).and_then(|d| d.link.clone()) else {
                return;
            };
            let context = match &top.target {
                Target::Cell { epochs, .. } => Some(epochs.clone()),
                Target::Alloc(id) => {
                    let profile = data.profile();
                    Some(util::lifetime(profile, &profile.allocations[*id]))
                }
                _ => None,
            };
            (target, context)
        } else {
            match self.tab {
                Tab::Heatmap => {
                    let (n, m) = (data.pages.len(), data.profile().epochs.len());
                    if n == 0 || m == 0 {
                        return;
                    }
                    let (rows, epochs) = self.heat.cursor(n, m);
                    (
                        Target::Cell {
                            pages: Rc::from(&data.pages[rows]),
                            epochs,
                        },
                        None,
                    )
                }
                Tab::Allocs => {
                    let Some(&id) = data.allocs(self.alloc_sort).get(self.allocs.cursor) else {
                        return;
                    };
                    (Target::Alloc(id), None)
                }
                Tab::Sites => {
                    let Some(s) = data.sites(self.site_sort).get(self.sites.cursor) else {
                        return;
                    };
                    (Target::Site(s.caller), None)
                }
            }
        };
        self.push(data, target, context);
    }

    pub fn push(&mut self, data: &Data, target: Target, context: Option<Range<EpochId>>) {
        self.forward.clear();
        self.stack.push(Detail {
            target,
            context,
            scroll: Scroll::default(),
            cache: None,
        });
        let lines = self.lines(data);
        if let Some(i) = lines.iter().position(|d| d.link.is_some()) {
            self.stack.last_mut().expect("just pushed").scroll.cursor = i;
        }
    }

    fn back(&mut self) {
        if let Some(d) = self.stack.pop() {
            self.forward.push(d);
        }
    }

    fn forward(&mut self) {
        if let Some(d) = self.forward.pop() {
            self.stack.push(d);
        }
    }

    // breadcrumb of this pane
    fn path(&self, data: &Data) -> Vec<String> {
        let tab = match self.tab {
            Tab::Heatmap => "heatmap",
            Tab::Allocs => "allocations",
            Tab::Sites => "call sites",
        };
        std::iter::once(tab.to_string())
            .chain(self.stack.iter().map(|d| detail::title(data, &d.target)))
            .collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pending {
    Go,
    ConfirmQuit,
    ConfirmDetach,
}

pub struct App {
    collector: Collector,
    pub data: Data,
    pub summary: String,
    pub pending_epochs: usize,
    pub stop_reason: Option<StopReason>,
    duration_refreshed: bool,
    pub panes: Vec<Pane>,
    pub focus: usize,
    pub help: bool,
    pub quit: bool,
    // pending commands
    pub pending: Option<Pending>,
}

impl App {
    pub fn new(collector: Collector) -> Self {
        let data = Data::new(collector.initial_maps().to_string());
        let summary = Self::format_summary(data.profile());
        let pending_epochs = collector.collected_epochs();
        let stop_reason = collector.stop_reason();
        App {
            collector,
            data,
            summary,
            pending_epochs,
            stop_reason,
            duration_refreshed: false,
            panes: vec![Pane::default()],
            focus: 0,
            help: false,
            quit: false,
            pending: None,
        }
    }

    fn format_summary(profile: &Profile) -> String {
        format!(
            "epochs {} | average hot pages/epoch {:.1} ",
            profile.epochs.len(),
            profile.hot_pages(),
        )
    }

    pub fn refresh(&mut self) -> bool {
        let (batches, final_tail) = self.collector.drain();
        let changed = self.data.ingest(batches, final_tail);
        if changed {
            for pane in &mut self.panes {
                pane.invalidate();
            }
            self.summary = Self::format_summary(self.data.profile());
        }
        let new_pending = self
            .collector
            .collected_epochs()
            .saturating_sub(self.data.profile().epochs.len());
        let new_stop = self.collector.stop_reason();
        let meta_changed = new_pending != self.pending_epochs || new_stop != self.stop_reason;
        self.pending_epochs = new_pending;
        self.stop_reason = new_stop;
        changed || meta_changed
    }

    pub fn detach(&mut self) -> bool {
        if self.stop_reason.is_some() {
            return false;
        }
        self.collector.detach();
        self.refresh();
        true
    }

    pub fn poll(&mut self) -> bool {
        let stop_reason = self.collector.stop_reason();
        let cleared_detach =
            stop_reason.is_some() && self.pending == Some(Pending::ConfirmDetach);
        if cleared_detach {
            self.pending = None;
        }
        if matches!(stop_reason, Some(StopReason::Duration)) && !self.duration_refreshed {
            self.duration_refreshed = true;
            self.refresh();
            return true;
        }
        let pending = self
            .collector
            .collected_epochs()
            .saturating_sub(self.data.profile().epochs.len());
        if cleared_detach || pending != self.pending_epochs || stop_reason != self.stop_reason {
            self.pending_epochs = pending;
            self.stop_reason = stop_reason;
            return true;
        }
        false
    }

    pub fn empty_prompt(&self) -> Option<&'static str> {
        if !self.data.profile().epochs.is_empty() {
            return None;
        }
        match &self.stop_reason {
            None => Some("collecting… press r to refresh, d to detach"),
            Some(_) if self.pending_epochs > 0 => Some("press r to load collected samples"),
            Some(_) => None,
        }
    }

    pub fn pane(&self) -> &Pane {
        &self.panes[self.focus]
    }

    pub fn pane_mut(&mut self) -> &mut Pane {
        &mut self.panes[self.focus]
    }

    fn pane_at(&self, pos: Position) -> Option<usize> {
        self.panes.iter().position(|p| p.area.contains(pos))
    }

    pub fn key(&mut self, k: KeyEvent) {
        if k.kind != KeyEventKind::Press {
            return;
        }
        if self.help {
            self.help = false;
            return;
        }
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);

        if ctrl && k.code == KeyCode::Char('c') {
            self.quit = true;
            return;
        }

        if let Some(pending) = self.pending.take() {
            match pending {
                Pending::Go => {
                    if !ctrl && k.code == KeyCode::Char('g') {
                        self.motion(Motion::Top);
                    }
                }
                Pending::ConfirmQuit => {
                    if !ctrl && matches!(k.code, KeyCode::Char('y' | 'Y')) {
                        self.quit = true;
                    }
                }
                Pending::ConfirmDetach => {
                    if !ctrl && matches!(k.code, KeyCode::Char('y' | 'Y')) {
                        self.detach();
                    }
                }
            }
            return;
        }

        match k.code {
            KeyCode::Char('d') if ctrl => self.motion(Motion::HalfDown),
            KeyCode::Char('u') if ctrl => self.motion(Motion::HalfUp),
            KeyCode::Char('f') if ctrl => self.motion(Motion::PageDown),
            KeyCode::Char('b') if ctrl => self.motion(Motion::PageUp),
            _ if ctrl => {}
            KeyCode::Char('q') => self.pending = Some(Pending::ConfirmQuit),
            KeyCode::Char('r') => {
                self.refresh();
            }
            KeyCode::Char('d') => {
                if self.stop_reason.is_none() {
                    self.pending = Some(Pending::ConfirmDetach);
                }
            }
            KeyCode::Char('?') => self.help = true,
            KeyCode::Char('g') => self.pending = Some(Pending::Go),
            KeyCode::Char('1') => self.pane_mut().switch(Tab::Heatmap),
            KeyCode::Char('2') => self.pane_mut().switch(Tab::Allocs),
            KeyCode::Char('3') => self.pane_mut().switch(Tab::Sites),
            KeyCode::Char('v') => self.split(),
            KeyCode::Char('x') => self.close_pane(),
            KeyCode::Char('H') => self.focus = self.focus.saturating_sub(1),
            KeyCode::Char('L') => self.focus = (self.focus + 1).min(self.panes.len() - 1),
            KeyCode::Esc | KeyCode::Backspace => self.pane_mut().back(),
            KeyCode::Tab => self.pane_mut().forward(),
            KeyCode::Enter => self.panes[self.focus].open(&self.data),
            KeyCode::Char('j') | KeyCode::Down => self.motion(Motion::Down(1)),
            KeyCode::Char('k') | KeyCode::Up => self.motion(Motion::Up(1)),
            KeyCode::Char('h') | KeyCode::Left => self.motion(Motion::Left(1)),
            KeyCode::Char('l') | KeyCode::Right => self.motion(Motion::Right(1)),
            KeyCode::Char('G') => self.motion(Motion::Bottom),
            KeyCode::Char('0') | KeyCode::Home => self.motion(Motion::Start),
            KeyCode::Char('$') | KeyCode::End => self.motion(Motion::End),
            KeyCode::PageDown => self.motion(Motion::PageDown),
            KeyCode::PageUp => self.motion(Motion::PageUp),
            KeyCode::Char('+') => self.panes[self.focus].zoom_epochs(&self.data, Zoom::In),
            KeyCode::Char('-') => self.panes[self.focus].zoom_epochs(&self.data, Zoom::Out),
            KeyCode::Char('>') => self.panes[self.focus].zoom_pages(&self.data, Zoom::In),
            KeyCode::Char('<') => self.panes[self.focus].zoom_pages(&self.data, Zoom::Out),
            KeyCode::Char('=') => self.panes[self.focus].fit(&self.data),
            KeyCode::Char('s') => self.panes[self.focus].cycle_sort(&self.data),
            _ => {}
        }
    }

    pub fn mouse(&mut self, m: MouseEvent) {
        let pos = Position {
            x: m.column,
            y: m.row,
        };
        match m.kind {
            MouseEventKind::ScrollDown if !self.help => {
                let i = self.pane_at(pos).unwrap_or(self.focus);
                self.panes[i].motion(&self.data, Motion::Down(3));
            }
            MouseEventKind::ScrollUp if !self.help => {
                let i = self.pane_at(pos).unwrap_or(self.focus);
                self.panes[i].motion(&self.data, Motion::Up(3));
            }
            MouseEventKind::Down(MouseButton::Left) => self.click(pos),
            _ => {}
        }
    }

    fn click(&mut self, pos: Position) {
        self.pending = None;
        if self.help {
            self.help = false;
            return;
        }
        let Some(i) = self.pane_at(pos) else {
            return;
        };
        if i != self.focus {
            self.focus = i;
            return;
        }
        self.panes[i].click(&self.data, pos);
    }

    fn motion(&mut self, m: Motion) {
        self.panes[self.focus].motion(&self.data, m);
    }

    fn split(&mut self) {
        let total: usize = self.panes.iter().map(|p| p.area.width as usize).sum();
        if total / (self.panes.len() + 1) < MIN_PANE_WIDTH {
            return;
        }
        let copy = self.pane().clone();
        self.focus += 1;
        self.panes.insert(self.focus, copy);
    }

    fn close_pane(&mut self) {
        if self.panes.len() > 1 {
            self.panes.remove(self.focus);
            self.focus = self.focus.min(self.panes.len() - 1);
        }
    }

    // breadcrumb of the focused pane
    pub fn path(&self) -> Vec<String> {
        self.pane().path(&self.data)
    }
}
