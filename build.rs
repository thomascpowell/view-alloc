use std::{env, fs, process::Command};

fn main() {
    let out = format!("{}/view_alloc.bpf.o", env::var("OUT_DIR").unwrap());
    let bpf_flags = fs::read_to_string("src/bpf/compile_flags.txt").unwrap();

    let status = Command::new(env::var("CLANG").unwrap_or("clang".into()))
        .args(bpf_flags.split_whitespace())
        .args(["src/bpf/view_alloc.bpf.c", "-o", &out])
        .status()
        .unwrap();
    assert!(status.success());

    println!("cargo:rerun-if-changed=src/bpf");
}
