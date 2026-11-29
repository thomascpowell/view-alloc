use super::{alloc::Tracer, page::Sampler};
use crate::model::{
    builder::Builder,
    types::{EpochId, Event, Kind, PageId, PageStatus, Profile, Time},
};
use anyhow::{Context, Result};
use std::{
    collections::HashMap,
    fs, io,
    path::Path,
    time::{Duration, Instant},
};

/**
 * Data collection loop.
 * Runs until the target exits, enter is pressed, or (optional) duration elapses.
 * */

pub fn run(
    pid: i32,
    epoch_length: Duration,
    duration: Option<Duration>,
    logging: bool,
) -> Result<Profile> {
    // ebpf allocation tracer
    let tracer = Tracer::attach(pid).with_context(|| format!("attaching tracer to pid {pid}"))?;

    // idle page sampler
    let sampler =
        Sampler::attach(pid).with_context(|| format!("attaching sampler to pid {pid}"))?;
    sampler.sample().context("initial sample")?;

    let proc_dir = format!("/proc/{pid}");
    let running = || Path::new(&proc_dir).exists();

    // no duration means run until enter or exit
    let deadline = duration.map(|d| Instant::now() + d);
    let expired = || deadline.is_some_and(|d| Instant::now() >= d);

    // memory map snapshot, kept for symbolization after the target exits
    let maps_path = format!("{proc_dir}/maps");
    let mut maps = fs::read_to_string(&maps_path).context("reading maps")?;

    // profile builder
    let mut builder = Builder::default();

    let mut epoch: EpochId = 0;
    let mut t_start = Time::now();

    while running() && !expired() && !wait_for_enter(epoch_length) {
        // get page statuses
        let statuses = match sampler.sample() {
            Ok(statuses) => statuses,
            Err(_) if !running() => break, // case: exiting mid-sample
            Err(e) => return Err(e).context(format!("sampling epoch {epoch}")),
        };

        // refresh snapshot
        maps = fs::read_to_string(&maps_path)
            .ok()
            .filter(|m| !m.is_empty())
            .unwrap_or(maps);

        // get pending events
        let events = tracer.consume().context("consuming events")?;
        if logging {
            print_epoch(epoch, &events, &statuses);
        }
        // update builder
        let t_end = Time::now();
        builder.epoch(t_start, t_end, events, statuses);
        t_start = t_end;
        epoch += 1;
    }

    // create final profile
    let events = tracer.consume().context("consuming events")?;
    Ok(builder.finish(events, maps))
}

fn wait_for_enter(timeout: Duration) -> bool {
    let mut fd = libc::pollfd {
        fd: libc::STDIN_FILENO,
        events: libc::POLLIN,
        revents: 0,
    };
    let ready = unsafe { libc::poll(&mut fd, 1, timeout.as_millis() as libc::c_int) } > 0;
    if ready {
        let _ = io::stdin().read_line(&mut String::new());
    }
    ready
}

fn print_epoch(epoch: EpochId, events: &[Event], statuses: &HashMap<PageId, PageStatus>) {
    let count = |status| statuses.values().filter(|&s| *s == status).count();
    let frees = events.iter().filter(|e| e.kind == Kind::Free).count();

    println!(
        "{:5} | allocs: {:6} frees: {:6} | total pages: {:6} | hot: {:6} cold: {:6} absent: {:6}",
        epoch,
        events.len() - frees,
        frees,
        statuses.len(),
        count(PageStatus::Hot),
        count(PageStatus::Cold),
        count(PageStatus::NotResident),
    );
}
