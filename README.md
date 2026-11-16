# view_alloc

An eBPF-based memory profiler for x86_64 Linux.

Features a page heatmap and navigation between pages, allocations, and call sites, down to the source code.

See [docs/deps.md](docs/deps.md) for dependencies.

## Usage
```sh
# build
cargo build

# or build and run
cargo run -- <args>

# usage information
view_alloc --help

# basic usage
view_alloc --pid=<pid>

# collection stops when you press enter (or the target exits)
```
