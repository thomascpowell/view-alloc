# view_alloc

An eBPF-based TUI memory profiler.

Features a page heatmap and navigation between pages, allocations, and call sites, down to the source code.

![Call sites tab](./docs/paper/figures/callsites.png)

## Structure and dependencies
- See [structure](docs/structure.md) for project structure
- See [deps](docs/deps.md) for information on dependencies
- See [the full docs directory](docs/README.md) for more information

## Usage

```sh
# Build
cargo build --release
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
sudo view_alloc --pid=<target_pid>
```
```sh
# With fixed profiling duration
sudo view_alloc --pid=<target_pid> --duration=<s>
```
