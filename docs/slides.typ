#import "@preview/slydst:0.1.5": *

#set text(
  font: "Inter Display",
)

// 30 seconds
#show: slides.with(
  title: "view_alloc",
  subtitle: "Visualizing page activity and allocations.",
  date: none,
  authors: "Thomas Powell",
  layout: "medium",
  ratio: 4 / 3,
  title-color: none,
  subslide-numbering: none,
)
#show heading.where(level: 2): it => it + v(.6em)
#set figure(numbering: none)

== The Problem
- Pages can be difficult to reason about from a programmer's perspective

- Memory use and allocation order are important for performance

- Goal: show which pages are hot over time, and which allocations live there

== Approach
- Attach to a running process by pid

- Data collected
  - Allocations: eBPF uprobes on (some) libc allocators
  - Page activity: `maps`, `pagemap`, and `page_idle/bitmap`
// maps: virtual address ranges
// pagemap: present bit + pfn
// kernel page_idle bitmap: per-pfn idle bit

- View
  - Page heatmap over time
  - Chronological list of all allocations
  - Open detail views on any page, allocation, or allocation site

== Locality Demo
#grid(
  columns: (1fr, 1fr),
  gutter: 1em,
  figure(
    image("figures/bad_locality.png", width: 100%),
    caption: [bad_locality.c (baseline)],
  ),
  figure(
    image("figures/good_locality.png", width: 100%),
    caption: [good_locality.c],
  ),
)

#v(1em)
#align(center)[108 -> 27 hot pages/epoch: *75% fewer*]
#align(center)[Note: Both programs access the same objects]

== Real Program (Niri)
#grid(
  columns: (1fr, 1fr),
  gutter: 1em,
  figure(
    image("figures/niri_heatmap.png", width: 100%),
    caption: [Heatmap],
  ),
  figure(
    image("figures/niri_allocations.png", width: 100%),
    caption: [Allocations],
  ),
)

== Progress
- Currently working
  - Data collection
  - Data visualization
  - Measured locality improvement in demo programs

- What's left
  - Allocation explanations
  - Improvements to real programs
  - Support for more allocators
