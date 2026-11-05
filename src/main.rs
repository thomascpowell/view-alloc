pub mod cli;
pub mod collect;
pub mod config;
pub mod model;
pub mod view;

fn main() {
    if let Err(e) = cli::run() {
        eprintln!("error: {e:#}");
        std::process::exit(1);
    }
}
