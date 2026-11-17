## Structure
```sh
# general project structure
# tree --gitignore --dirsfirst
# some files hidden for clarity

├── demos # demo C programs
├── docs  # documentation
├── src
│   ├── bpf
│   │   ├── view_alloc.bpf.c
│   │   └── view_alloc.h
│   ├── collect
│   │   ├── alloc.rs
│   │   ├── mod.rs
│   │   ├── page.rs
│   │   └── run.rs
│   ├── model
│   │   ├── builder.rs
│   │   ├── mod.rs
│   │   ├── symbolize.rs
│   │   └── types.rs
│   ├── view
│   │   ├── allocs.rs
│   │   ├── app.rs
│   │   ├── detail.rs
│   │   ├── heatmap.rs
│   │   ├── mod.rs
│   │   ├── sites.rs
│   │   └── util.rs
│   ├── cli.rs
│   └── main.rs
├── build.rs
├── Cargo.lock
├── Cargo.toml
├── flake.lock
├── flake.nix
└── README.md
```
