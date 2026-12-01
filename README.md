# view_alloc

An eBPF-based memory profiler for x86_64 Linux.

Features a page heatmap and navigation between pages, allocations, and call sites, down to the source code.

## Structure and dependencies

Short version: use `nix develop` or install the [listed dependencies](https://github.com/thomascpowell/view_alloc/blob/main/flake.nix#L18) using your distribution's package manager.
- See [structure](docs/structure.md) for project structure
- See [deps](docs/deps.md) for information on dependencies
- See [the full docs directory](docs/README.md) for more information

## Usage

The profiler attaches to a process by its pid. Press enter at any time to interrupt the profiler and start the TUI.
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
sudo view_alloc --help
```
```sh
# Basic usage
sudo view_alloc --pid=<target_pid>
```

```sh
# With fixed profiling duration
sudo view_alloc --pid=<target_pid> --duration=<s>
```

## Miscellaneous information 

- All code and documentation in this repository is the work of Thomas Powell
- Tested on NixOS (vers. 26.05, kernel vers. 7.3.0) on bare metal (8c/8t Intel, 32GB of memory)
- Licensed under the GPL-3.0
