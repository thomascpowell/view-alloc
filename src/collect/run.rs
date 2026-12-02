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
    thread,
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
    let tracer = Tracer::attach(pid).with_context(|| format!("tracer to pid {pid}"))?;
    let proc_dir = format!("/proc/{pid}");
    let running = || Path::new(&proc_dir).exists();
    let maps_path = format!("{proc_dir}/maps");
    let mut maps = fs::read_to_string(&maps_path).context("reading maps")?;
    let sampler = Sampler::attach(pid).with_context(|| format!("sampler to pid {pid}"))?;
    sampler.sample(&maps).context("initial sample")?;
    let deadline = duration.map(|d| Instant::now() + d);
    let expired = || deadline.is_some_and(|d| Instant::now() >= d);
    let mut builder = Builder::default();
    let mut epoch: EpochId = 0;
    let mut t_start = Time::now();

    while running() && !expired() && !wait_for_enter(epoch_length) {
        // refresh memory map snapshot
        match fs::read_to_string(&maps_path) {
            Ok(m) if !m.is_empty() => maps = m,
            _ if !running() => break,
            Ok(_) => {}
            Err(e) => return Err(e).context(format!("reading maps epoch {epoch}")),
        }

        // get page statuses
        let statuses = match sampler.sample(&maps) {
            Ok(statuses) => statuses,
            Err(_) if !running() => break, // case: exiting mid-sample
            Err(e) => return Err(e).context(format!("sampling epoch {epoch}")),
        };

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
    if unsafe { libc::isatty(libc::STDIN_FILENO) } == 0 {
        thread::sleep(timeout);
        return false;
    }
    let mut fd = libc::pollfd {
        fd: libc::STDIN_FILENO,
        events: libc::POLLIN,
        revents: 0,
    };
    if unsafe { libc::poll(&mut fd, 1, timeout.as_millis() as libc::c_int) } <= 0 {
        return false;
    }
    io::stdin()
        .read_line(&mut String::new())
        .is_ok_and(|n| n > 0)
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
