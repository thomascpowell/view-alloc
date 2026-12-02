#import "plots.typ": locality_plot, race_plot

#let commit = sys.inputs.at("commit", default: none)
#let repo = sys.inputs.at("repo", default: none)
#let repo = if repo != none { repo.trim(".git", at: end, repeat: false) }

#set page(
  paper: "us-letter",
  margin: 1in,
  footer: context [Powell #h(1fr) #counter(page).display()],
)
#set par(
  justify: true,
)
#set text(
  font: "Liberation Serif",
  size: 10pt,
)

#show raw.where(block: false): box.with(
  fill: rgb("#eeeeee"),
  inset: (x: 3pt, y: 0pt),
  outset: (y: 3pt),
  radius: 2pt,
)


#show raw.where(block: true): box.with(
  fill: rgb("#eeeeee"),
  inset: 10pt,
  radius: 5pt,
)

#set table(
  align: left,
  stroke: (x, y) => (
    left: if x > 0 { 0.5pt },
    bottom: if y == 0 { 0.5pt },
  ),
)
// #show table: block.with(stroke: 0.5pt)

// title and team members
== Final Report: ViewAlloc
\
Author: Thomas Powell
#if repo != none [ \ Repository: #link(repo) ]
#if commit != none [ \ Commit: #raw(commit)  ]

\
// problem and approach:
// why the problem matters, how it is handled today, and what you built.
=== Problem and Approach
#par[
  Profilers are used to identify memory-related issues including leaks, poor locality, and inefficient allocations, ultimately helping to resolve performance issues and security vulnerabilities. However, existing tools tend to keep allocation data and access data separate. DAMON can tell you how often a memory region is used, but not where or by whom it was allocated. Conversely, BCC Memleak can symbolize an allocation and tell you if it's freed, but it can't tell how active the memory region is. This is not an oversight by the developers: the data sources are very different, so it makes sense to have feature-rich, specialized tools for each. On the other hand, this means users need both tools and manual cross-referencing to answer basic questions such as "which call sites allocate memory that isn't used often?"
]

#par[
  The goal of ViewAlloc from the beginning was to create a text user interface (TUI) that combines allocation attribution and access behavior, allowing users to quickly understand how their program uses memory. ViewAlloc attaches to a running program by `pid`, profiles for either a fixed duration or until interrupted, then launches the TUI to display the results. Users can explore allocation times and symbolized locations, as well as a page heatmap showing activity over time. While it has limitations compared to larger, single-purpose open-source projects, for many common use-cases it is far easier to use.
]
\
// technical detail:
// enough for someone else to reimplement it.
// explain it in words and figures.
// do not paste code, but short pseudocode is fine.
=== Implementation
#par[
  ViewAlloc is an eBPF-based memory profiler for x86_64 Linux, primarily written in Rust, with the eBPF itself being written in C. Build dependencies are managed by Cargo, while development dependencies are managed using Nix. The program's entry point is a CLI argument parser that takes in a `pid` and starts the collection loop. The collection loop divides time into "epochs", which is the time in which all data is collected and processed. The collection loop runs until the target program exits, the user presses `enter`, or a custom duration elapses. When the collection loop exits, the TUI immediately starts, allowing the user to explore the data in full. Epoch duration, logging, and the collection duration can be configured using CLI arguments. Additionally, users can skip the TUI and have the program instead print a concise summary to `stdout`. The rest of this section will be dedicated to detailed explanations of the data sources, collection loop, and TUI in turn.
]
#par[
  The eBPF, written in C, is the first data source. It is responsible for turning libc allocator calls into events that the userspace reads from a ring buffer. For `malloc`, `calloc`, `realloc`, and `free`, a `uprobe` is used to record arguments. With the exception of `free`, a `uretprobe` is used to track returned pointers as well. Each event (pointer, size, caller address, timestamp) goes to a ring buffer that the userspace Rust program drains each epoch.
]
#par[
  The second data source is the kernel's idle page tracking, which can be accessed from userspace. The first step is reading `/proc/<pid>/maps`, which contains virtual address ranges that are used by the process. The second step is reading `/proc/<pid>/pagemap`, which returns a present bit and the physical frame number (PFN). The final step is reading `/sys/kernel/mm/page_idle/bitmap`, which is indexed by PFN, one bit per page, read and written in aligned 64-bit words. As soon as collection begins, the program marks every resident page in the mapped ranges as idle by setting all of the bits. When a frame is accessed, the kernel unsets the bit. At the end of each epoch, if the bit is still 1, the page wasn't touched (cold). If it's 0, it was accessed (hot). Then, all of the bits are set again so the cycle can repeat.
]
#pagebreak()
#par[
  The collection loop, as mentioned previously, divides time into epochs. Every epoch, the collection loop processes both data sources and incrementally builds the final data structure (called a `Profile`) using the `Builder`. For the first data source, all events are drained from the ring buffer. These are used to build a timestamped list of all allocations, including their size, call site, and location. The `Builder` also maintains a map between pointers and allocations. This allows mapping of `free` and `realloc` calls to earlier allocation records, which is used to fill in time freed and to link between related allocations in the final TUI. The second data source, page activity (measured once per epoch), is used to build an activity timeline for each page. When the collection loop exits, the final step is correlating allocations with the pages they span. @fig-code below shows the collection loop.
]

\
#figure(
  align(left)[
    ```rust
    let tracer = Tracer::attach(pid);
    let sampler = Sampler::attach(pid);
    let mut maps = read("/proc/<pid>/maps");
    sampler.sample(&maps); // mark pages idle
    let mut builder = Builder::default();
    let mut t_start = Time::now();

    while running(pid) && !exceeded(duration) && !enter_pressed(epoch_duration) {
        maps = read("/proc/<pid>/maps");
        let statuses = sampler.sample(&maps);
        let events = tracer.consume();
        let t_end = Time::now();
        builder.epoch(t_start, t_end, events, statuses);
        t_start = t_end;
    }
    builder.finish(tracer.consume(), maps)
    ```
  ],
  caption: [Collection loop pseudocode],
) <fig-code>

\
#par[
  The TUI launches as soon as the final `Profile` is built at the end of the collection loop. It is fully interactive and supports Vim-like keybinds, arrow keys, and mouse input. @tbl-views lists the different views available in the TUI, as well as which views link to which other views. @fig-heatmap and @fig-callsites in the Appendix show screenshots of the TUI after profiling Niri (a Wayland window manager). The symbolization is handled lazily in the TUI using `addr2line` with a saved snapshot of `/proc/<pid>/maps`. Each captured caller address is mapped to a file offset, translated to an ELF virtual address via the binary’s loadable segments, and queried for its function name and DWARF source location.
]

\
#figure(
  table(
    columns: (auto, 1fr, auto),
    table.header([View], [Shows], [Links to]),
    [Heatmap (tab)], [Pages #math.times epochs, colored by fraction of samples hot], [Cell],
    [Allocations (tab)], [All allocations: times, size, caller], [Allocation],
    [Call sites (tab)], [All call sites: count, bytes, hot page-epochs], [Call site],
    [Cell], [A block of pages and epochs], [Page, Allocation],
    [Page], [Status over all epochs and related allocations], [Allocation],
    [Allocation], [Address range, lifetime, caller, realloc chain, pages], [Call site, Allocation, Page],
    [Call site], [Aggregate stats, source snippet], [Allocation],
  ),
  caption: [Views available in the ViewAlloc TUI],
) <tbl-views>

#pagebreak()
// evaluation results:
// your setup, your baseline, and what the numbers show.
// do not just restate the numbers a figure already shows.
// explain why they turned out that way.
=== Evaluation and Results
#par[
  Two benchmarks were used to determine if ViewAlloc behaves as expected. The first measures overhead: how much slower does a program run while it is being profiled? The second examines functionality: can ViewAlloc be used to measure and explain a difference between two C programs? Both benchmarks were run with a sample size of 10, alternating trials, and medians reported. The machine used runs NixOS (version 26.05, kernel version 7.3.0) on bare metal (8 core Intel processor, 32GB of memory).
]

#par[
  The first benchmark measures how much overhead is added when profiling. In order to properly measure this, a dedicated test program was created: `workload.c`. This program has a total of 36,096 (`malloc` + `free`) eBPF events, while performing some CPU-bound work in between. The program is designed to produce about as many events as a demanding program while being simple enough to fully explain. @fig-overhead shows that profiling `workload.c` increases runtime by about 51% when compared to the baseline. While this is a substantial slowdown, it is more than usable. For programs that produce fewer eBPF events, the slowdown is much less. Overall, this benchmark indicates that ViewAlloc has low enough overhead to be used with real-world programs.
]

#par[
  The second benchmark is called the locality benchmark, because it measures the difference between two C programs: `bad_locality.c` and `good_locality.c`. The former was written before ViewAlloc existed, as a baseline. It writes a single object to each allocated page, then accesses them at random. Once ViewAlloc had a working prototype, `good_locality.c` was created. It performs the same workload, but packs the objects into as few pages as possible. @fig-locality shows the difference when profiling the two: `good_locality.c` uses about 80% fewer hot pages per epoch. Manually profiling both programs shows a clear visual difference, with the page heatmaps showing that `good_locality.c` uses fewer pages per epoch, and that those pages are hot more often. Each program has two allocation sites, both symbolize correctly, display a code snippet, and point to their pages. Overall, this benchmark is strong validation that ViewAlloc can be used to measure and improve memory use.
]

\
#grid(
  columns: (1fr, 1fr),
  gutter: 1cm,
  [#figure(
    race_plot(),
    caption: [Runtime of `workload.c` unprofiled vs. profiled (10 trials, 50ms epochs)],
  ) <fig-overhead>],
  [#figure(
    locality_plot(),
    caption: [Hot pages per epoch for `bad_locality.c` vs. `good_locality.c` (10 trials, 10s, 50ms epochs)],
  ) <fig-locality>],
)

// what does not work or was not tested, and what you would do next.
#pagebreak()
=== Limitations and Next Steps
#par[
  The primary limitation of ViewAlloc currently is that it only supports dynamically linked libc allocators. I plan to work on this project more in the future, and this will be the first issue I address. While it has produced good results with real-world programs in my testing, I would like to support as many allocators as possible to improve compatibility.
]

\
// contribution table: one row per member.
// ai use statement: which tools you used, and what for.
=== AI Use and Contribution Table
#par[
  LLM-based workflows were used to assist with program design and development, but were never used as a substitute for my own understanding.
  All text in the repository's documentation and this report are handwritten. For these parts of the project, LLMs were used in a read-only capacity to ensure correctness.
]

#table(
  columns: (auto, auto),
  table.header([Name], [Contribution]),
  [Thomas], [The entire project],
)

\
=== Appendix

#grid(
  columns: (1fr, 1fr),
  gutter: 1cm,
  [#figure(
    image("figures/heatmap.png", width: 100%),
    caption: [Heatmap tab],
  ) <fig-heatmap>],
  [#figure(
    image("figures/callsites.png", width: 100%),
    caption: [Call sites tab],
  ) <fig-callsites>],
)
