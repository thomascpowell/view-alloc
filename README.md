# view_alloc

An eBPF-based memory profiler for x86_64 Linux.

Features a page heatmap and navigation between pages, allocations, and call sites, down to the source code.

## Structure and dependencies

Short version: use `nix develop` or install the [listed dependencies](https://github.com/thomascpowell/view_alloc/blob/main/flake.nix#L18) using your distribution's package manager.
- See [docs/structure.md](docs/structure.md) for project structure
- See [docs/deps.md](docs/deps.md) for for information on dependencies

## Usage

The profiler attaches to a process by its pid. Press enter to stop profiling and start the TUI.
```sh
# Build
cargo build
```
```sh
# Build and run
cargo run -- <args>
```
```sh
# Usage information
view_alloc --help
```
```sh
# Basic usage
view_alloc --pid=<target_pid>
```

## Miscellaneous information 

- All code and documentation in this repository is the work of Thomas Powell
- Tested on a NixOS (vers. 26.05, kernel vers. 7.3.0) machine (bare metal) with an Intel processor (8 cores) and 32GB of memory
- License: GPL-3.0
