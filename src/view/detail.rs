use std::ops::Range;

use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Style, Stylize},
    text::{Line, Span},
    widgets::{Block, Paragraph},
};

use super::{
    allocs,
    app::{App, Detail, Target},
    heatmap::{Tally, strip},
    util,
};
use crate::model::{
    symbolize::Symbolizer,
    types::{AllocationId, EpochId, PAGE_SIZE, PageId, Profile},
};

/**
 * Detail views.
 * */

const MAX_ROWS: usize = 5000;
const PREFIX: usize = 18;
const SOURCE_CONTEXT: usize = 3;

pub struct DLine {
    pub line: Line<'static>,
    pub link: Option<Target>,
}

fn text(s: impl Into<String>) -> DLine {
    DLine {
        line: Line::raw(s.into()),
        link: None,
    }
}

fn blank() -> DLine {
    text("")
}

fn heading(s: impl Into<String>) -> DLine {
    DLine {
        line: Line::raw(s.into()).bold(),
        link: None,
    }
}

fn field(key: &str, value: impl Into<String>) -> DLine {
    text(format!("  {key:<16}{}", value.into()))
}

fn link(mut d: DLine, target: Target) -> DLine {
    d.link = Some(target);
    d
}

fn more(out: &mut Vec<DLine>, total: usize) {
    if total > MAX_ROWS {
        out.push(text(format!("  … {} more", total - MAX_ROWS)));
    }
}

fn alloc_link(profile: &Profile, id: AllocationId, mark: bool) -> DLine {
    let mark = if mark { '*' } else { ' ' };
    link(
        text(format!("{mark} {}", allocs::row(profile, id))),
        Target::Alloc(id),
    )
}

fn page_link(profile: &Profile, id: PageId, epochs: Range<EpochId>, width: usize) -> DLine {
    let label = util::addr(id * PAGE_SIZE);
    let mut spans = vec![Span::raw(format!("  {label:>14}  "))];
    spans.extend(strip(profile, id, epochs, width.saturating_sub(PREFIX)));
    link(
        DLine {
            line: Line::from(spans),
            link: None,
        },
        Target::Page(id),
    )
}

pub fn build(app: &App, d: &Detail, width: usize) -> Vec<DLine> {
    let profile = app.profile;
    match &d.target {
        Target::Cell { rows, epochs } => {
            cell(profile, &app.pages[rows.clone()], epochs.clone(), width)
        }
        Target::Page(id) => page(profile, *id, d.context.clone(), width),
        Target::Alloc(id) => alloc(profile, &app.sym, *id, width),
        Target::Site(caller) => site(profile, &app.sym, *caller),
    }
}

// short name for the breadcrumb
pub fn title(app: &App, target: &Target) -> String {
    match target {
        Target::Cell { rows, epochs } => format!(
            "cell {} (+{}) × epoch {}",
            util::addr(app.pages[rows.start] * PAGE_SIZE),
            rows.len(),
            util::epochs(epochs)
        ),
        Target::Page(id) => format!("page {}", util::addr(id * PAGE_SIZE)),
        Target::Alloc(id) => format!("allocation #{id}"),
        Target::Site(caller) => format!("site {}", site_name(&app.sym, *caller)),
    }
}

fn cell(profile: &Profile, pages: &[PageId], epochs: Range<EpochId>, width: usize) -> Vec<DLine> {
    let (t_start, t_end) = util::window(profile, &epochs);
    let tally = Tally::of(profile, pages, epochs.clone());
    let first = pages[0] * PAGE_SIZE;
    let last = (pages[pages.len() - 1] + 1) * PAGE_SIZE;

    let mut out = vec![
        heading(format!(
            "cell: {} pages × {} epochs",
            pages.len(),
            epochs.len()
        )),
        field(
            "addresses",
            format!("{} – {}", util::addr(first), util::addr(last)),
        ),
        field(
            "epochs",
            format!(
                "{}  ({} – {})",
                util::epochs(&epochs),
                util::time(profile, t_start),
                util::time(profile, t_end)
            ),
        ),
        field("samples", tally.summary()),
    ];
    if tally.mapped() > 0 {
        out.push(field(
            "hot",
            format!(
                "{:.1}% of mapped",
                100.0 * tally.hot as f64 / tally.mapped() as f64
            ),
        ));
    }

    out.push(blank());
    out.push(heading(format!("pages ({})", pages.len())));
    for &id in pages.iter().take(MAX_ROWS) {
        out.push(page_link(profile, id, epochs.clone(), width));
    }
    more(&mut out, pages.len());

    // allocations overlapping these pages during these epochs
    let mut ids: Vec<AllocationId> = pages
        .iter()
        .filter_map(|id| profile.pages.get(id))
        .flat_map(|p| p.allocation_ids.iter().copied())
        .filter(|&id| profile.allocations[id].live_between(t_start, t_end))
        .collect();
    ids.sort_unstable();
    ids.dedup();

    out.push(blank());
    out.push(heading(format!("live allocations ({})", ids.len())));
    for &id in ids.iter().take(MAX_ROWS) {
        out.push(alloc_link(profile, id, false));
    }
    more(&mut out, ids.len());
    out
}

fn page(
    profile: &Profile,
    id: PageId,
    context: Option<Range<EpochId>>,
    width: usize,
) -> Vec<DLine> {
    let base = id * PAGE_SIZE;
    let mut out = vec![
        heading(format!("page {}", util::addr(base))),
        field(
            "addresses",
            format!("{} – {}", util::addr(base), util::addr(base + PAGE_SIZE)),
        ),
    ];

    let ids: Vec<AllocationId> = match profile.pages.get(&id) {
        Some(page) => {
            let all = 0..profile.epochs.len();
            let sampled = page.first_epoch..page.last_epoch() + 1;
            out.push(field(
                "sampled",
                format!("epochs {}", util::epochs(&sampled)),
            ));
            out.push(field(
                "samples",
                Tally::of(profile, &[id], all.clone()).summary(),
            ));
            out.push(blank());
            out.push(heading("all epochs"));
            let mut spans = vec![Span::raw("  ")];
            spans.extend(strip(profile, id, all, width.saturating_sub(2)));
            out.push(DLine {
                line: Line::from(spans),
                link: None,
            });
            page.allocation_ids.clone()
        }
        None => {
            out.push(field("sampled", "never"));
            (0..profile.allocations.len())
                .filter(|&a| {
                    let (start, end) = profile.allocations[a].page_range();
                    (start..end).contains(&id)
                })
                .collect()
        }
    };

    let window = context
        .filter(|r| !r.is_empty())
        .map(|r| (util::window(profile, &r), r));
    out.push(blank());
    out.push(heading(match &window {
        Some((_, r)) => format!(
            "allocations ever on this page ({}) · * live in epochs {}",
            ids.len(),
            util::epochs(r)
        ),
        None => format!("allocations ever on this page ({})", ids.len()),
    }));
    for &a in ids.iter().take(MAX_ROWS) {
        let mark = window
            .as_ref()
            .is_some_and(|((t0, t1), _)| profile.allocations[a].live_between(*t0, *t1));
        out.push(alloc_link(profile, a, mark));
    }
    more(&mut out, ids.len());
    out
}

fn alloc(profile: &Profile, sym: &Symbolizer, id: AllocationId, width: usize) -> Vec<DLine> {
    let a = &profile.allocations[id];
    let at = |t| match util::epoch_at(profile, t) {
        Some(e) => format!("{}  (epoch {e})", util::time(profile, t)),
        None => util::time(profile, t),
    };
    let life = util::lifetime(profile, a);

    let mut out = vec![
        heading(format!("allocation #{id}")),
        field("base", util::addr(a.base)),
        field("bound", util::addr(a.bound)),
        field(
            "size",
            format!("{}  ({} B)", util::size(a.bound - a.base), a.bound - a.base),
        ),
        link(
            field(
                "caller",
                format!("{}  → call site", site_name(sym, a.caller)),
            ),
            Target::Site(a.caller),
        ),
        field("allocated", at(a.t_allocated)),
        field("freed", a.t_freed.map_or("live at end".into(), at)),
        field("live epochs", util::epochs(&life)),
        field(
            "hot page·epochs",
            util::hot_page_epochs(profile, a).to_string(),
        ),
    ];
    if let Some(prev) = a.realloc_of {
        out.push(link(
            field("realloc of", format!("#{prev}")),
            Target::Alloc(prev),
        ));
    }
    if let Some(next) = profile
        .allocations
        .iter()
        .position(|b| b.realloc_of == Some(id))
    {
        out.push(link(
            field("realloc into", format!("#{next}")),
            Target::Alloc(next),
        ));
    }

    let (start, end) = a.page_range();
    out.push(blank());
    out.push(heading(format!(
        "pages ({}) · epochs {} (lifetime)",
        end - start,
        util::epochs(&life)
    )));
    for pg in (start..end).take(MAX_ROWS) {
        out.push(page_link(profile, pg, life.clone(), width));
    }
    more(&mut out, end - start);
    out
}

// get some of the source code, if available
fn source(out: &mut Vec<DLine>, file: &str, line: u32) {
    let Ok(src) = std::fs::read_to_string(file) else {
        return;
    };
    let line = line as usize;
    let first = line.saturating_sub(SOURCE_CONTEXT).max(1);
    out.push(heading(format!("{file}:{line}")));
    for (n, s) in src.lines().enumerate().map(|(i, s)| (i + 1, s)) {
        if n < first {
            continue;
        }
        if n > line + SOURCE_CONTEXT {
            break;
        }
        let d = text(format!("{} {n:>5}  {s}", if n == line { '>' } else { ' ' }));
        out.push(if n == line {
            DLine {
                line: d.line.bold(),
                ..d
            }
        } else {
            d
        });
    }
    out.push(blank());
}

fn site_name(sym: &Symbolizer, caller: usize) -> String {
    match sym.lookup(caller) {
        Some(loc) => format!("{} {}", util::addr(caller), loc.label),
        None => util::addr(caller),
    }
}

fn site(profile: &Profile, sym: &Symbolizer, caller: usize) -> Vec<DLine> {
    let ids: Vec<AllocationId> = (0..profile.allocations.len())
        .filter(|&id| profile.allocations[id].caller == caller)
        .collect();
    let allocations = || ids.iter().map(|&id| &profile.allocations[id]);
    let bytes: usize = allocations().map(|a| a.bound - a.base).sum();
    let live = allocations().filter(|a| a.t_freed.is_none()).count();
    let reallocs = allocations().filter(|a| a.realloc_of.is_some()).count();
    let hot: usize = allocations()
        .map(|a| util::hot_page_epochs(profile, a))
        .sum();

    let mut out = vec![
        heading(format!("call site {}", site_name(sym, caller))),
        field("allocations", ids.len().to_string()),
        field("live at end", live.to_string()),
        field("reallocs", reallocs.to_string()),
        field("total size", util::size(bytes)),
        field("mean size", util::size(bytes / ids.len().max(1))),
        field("hot page epochs", hot.to_string()),
        blank(),
        heading(format!("allocations ({})", ids.len())),
    ];
    if let Some((file, line)) = sym.lookup(caller).and_then(|l| l.src.clone()) {
        source(&mut out, &file, line);
    }
    for &id in ids.iter().take(MAX_ROWS) {
        out.push(alloc_link(profile, id, false));
    }
    more(&mut out, ids.len());
    out
}

pub fn draw(f: &mut Frame, area: Rect, app: &mut App) {
    let Some(top) = app.stack.last() else {
        return;
    };
    let block = Block::bordered().title(format!(" {} ", title(app, &top.target)));
    let inner = block.inner(area);
    f.render_widget(block, area);
    app.detail_area = inner;

    let lines = app.lines();
    let scroll = &mut app.stack.last_mut().expect("checked above").scroll;
    scroll.fit(inner.height as usize, lines.len());

    let visible = scroll
        .visible(lines.len())
        .map(|i| {
            let d = &lines[i];
            let mut line = d.line.clone();
            if d.link.is_some() {
                line = line.patch_style(Style::new().fg(Color::Cyan));
            }
            if i == scroll.cursor {
                line = line.reversed();
            }
            line
        })
        .collect::<Vec<_>>();
    f.render_widget(Paragraph::new(visible), inner);
}
