use super::{alloc::Tracer, page::Sampler};
use crate::model::{
    builder::Builder,
    types::{EpochId, Event, Kind, PageSample, PageStatus, Profile, RangeStatuses, Time},
};
use anyhow::{Context, Result};
use std::{
    fs, io,
    path::Path,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

/**
 * Data collection loop
 * blocking for --skip-tui, background thread for live TUI
 * */

const MAX_PENDING_BYTES: usize = 512 * 1024 * 1024;

pub struct EpochBatch {
    pub t_start: Time,
    pub t_end: Time,
    pub events: Vec<Event>,
    pub statuses: PageSample,
    pub maps: Option<String>,
}

impl EpochBatch {
    fn approx_bytes(&self) -> usize {
        let statuses = self.statuses.capacity() * std::mem::size_of::<(usize, RangeStatuses)>()
            + self
                .statuses
                .iter()
                .map(|(_, r)| r.heap_bytes())
                .sum::<usize>();
        let events = self.events.capacity() * std::mem::size_of::<Event>();
        let maps = self.maps.as_ref().map_or(0, String::capacity);
        std::mem::size_of::<Self>() + statuses + events + maps
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StopReason {
    Exited,
    Duration,
    Detached,
    BufferFull,
    Error(String),
}

struct Finished {
    reason: StopReason,
    final_events: Option<Vec<Event>>,
    final_maps: Option<String>,
}

struct Shared {
    collected_epochs: AtomicUsize,
    pending_bytes: AtomicUsize,
    stop: (Mutex<bool>, Condvar),
    done: Mutex<Option<Finished>>,
}

pub struct Collector {
    initial_maps: String,
    rx: mpsc::Receiver<(EpochBatch, usize)>,
    shared: Arc<Shared>,
    handle: Option<thread::JoinHandle<()>>,
}

impl Collector {
    pub fn initial_maps(&self) -> &str {
        &self.initial_maps
    }

    pub fn collected_epochs(&self) -> usize {
        self.shared.collected_epochs.load(Ordering::Acquire)
    }

    pub fn stop_reason(&self) -> Option<StopReason> {
        self.shared
            .done
            .lock()
            .unwrap()
            .as_ref()
            .map(|f| f.reason.clone())
    }

    // Drain all queued epochs and, if collection has finished, any trailing events.
    pub fn drain(&self) -> (Vec<EpochBatch>, Option<(Vec<Event>, Option<String>)>) {
        // Read `done` before draining `rx` so any final events correspond to epochs already in `rx`.
        let final_tail = {
            let mut done = self.shared.done.lock().unwrap();
            done.as_mut().and_then(|f| {
                let events = f.final_events.take();
                let maps = f.final_maps.take();
                if events.is_some() || maps.is_some() {
                    Some((events.unwrap_or_default(), maps))
                } else {
                    None
                }
            })
        };
        let mut batches = Vec::new();
        let mut drained_bytes = 0usize;
        for (batch, bytes) in self.rx.try_iter() {
            drained_bytes += bytes;
            batches.push(batch);
        }
        if drained_bytes > 0 {
            self.shared
                .pending_bytes
                .fetch_sub(drained_bytes, Ordering::AcqRel);
        }
        (batches, final_tail)
    }
    pub fn detach(&mut self) {
        let (lock, cvar) = &self.shared.stop;
        *lock.lock().unwrap() = true;
        cvar.notify_one();
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for Collector {
    fn drop(&mut self) {
        self.detach();
    }
}

pub fn spawn(pid: i32, epoch_length: Duration, duration: Option<Duration>) -> Result<Collector> {
    let (init_tx, init_rx) = mpsc::sync_channel::<Result<String>>(1);
    let (tx, rx) = mpsc::channel::<(EpochBatch, usize)>();
    let shared = Arc::new(Shared {
        collected_epochs: AtomicUsize::new(0),
        pending_bytes: AtomicUsize::new(0),
        stop: (Mutex::new(false), Condvar::new()),
        done: Mutex::new(None),
    });
    let worker_shared = Arc::clone(&shared);

    let handle = thread::spawn(move || {
        let attach = || -> Result<(Tracer, Sampler, String, String, String)> {
            let tracer = Tracer::attach(pid).with_context(|| format!("tracer to pid {pid}"))?;
            let proc_dir = format!("/proc/{pid}");
            let maps_path = format!("{proc_dir}/maps");
            let maps = fs::read_to_string(&maps_path).context("reading maps")?;
            let mut sampler =
                Sampler::attach(pid).with_context(|| format!("sampler to pid {pid}"))?;
            sampler.sample(&maps).context("initial sample")?;
            Ok((tracer, sampler, proc_dir, maps_path, maps))
        };

        let (tracer, mut sampler, proc_dir, maps_path, mut maps) = match attach() {
            Ok(state) => {
                if init_tx.send(Ok(state.4.clone())).is_err() {
                    return;
                }
                state
            }
            Err(e) => {
                let _ = init_tx.send(Err(e));
                return;
            }
        };

        let running = || Path::new(&proc_dir).exists();
        let deadline = duration.map(|d| Instant::now() + d);
        let expired = || deadline.is_some_and(|d| Instant::now() >= d);
        let mut last_sent_maps = maps.clone();
        let mut epoch: EpochId = 0;
        let mut t_start = Time::now();

        let reason = loop {
            if !running() {
                break StopReason::Exited;
            }
            if expired() {
                break StopReason::Duration;
            }
            let wait = match deadline {
                Some(d) => epoch_length.min(d.saturating_duration_since(Instant::now())),
                None => epoch_length,
            };
            if wait_stopped(&worker_shared.stop, wait) {
                break StopReason::Detached;
            }

            // refresh memory map snapshot
            match fs::read_to_string(&maps_path) {
                Ok(m) if !m.is_empty() => maps = m,
                _ if !running() => break StopReason::Exited,
                Ok(_) => {}
                Err(e) => break StopReason::Error(format!("reading maps epoch {epoch}: {e}")),
            }

            // get page statuses
            let statuses = match sampler.sample(&maps) {
                Ok(statuses) => statuses,
                Err(_) if !running() => break StopReason::Exited,
                Err(e) => break StopReason::Error(format!("sampling epoch {epoch}: {e}")),
            };

            // get pending events
            let events = match tracer.consume() {
                Ok(events) => events,
                Err(e) => break StopReason::Error(format!("consuming events: {e}")),
            };

            let t_end = Time::now();
            let changed_maps = (maps != last_sent_maps).then(|| {
                last_sent_maps.clone_from(&maps);
                maps.clone()
            });
            let batch = EpochBatch {
                t_start,
                t_end,
                events,
                statuses,
                maps: changed_maps,
            };
            let batch_bytes = batch.approx_bytes();
            let prev = worker_shared
                .pending_bytes
                .fetch_add(batch_bytes, Ordering::AcqRel);
            if prev.saturating_add(batch_bytes) > MAX_PENDING_BYTES {
                worker_shared
                    .pending_bytes
                    .fetch_sub(batch_bytes, Ordering::AcqRel);
                break StopReason::BufferFull;
            }
            if tx.send((batch, batch_bytes)).is_err() {
                worker_shared
                    .pending_bytes
                    .fetch_sub(batch_bytes, Ordering::AcqRel);
                break StopReason::Detached;
            }
            worker_shared
                .collected_epochs
                .fetch_add(1, Ordering::Release);
            t_start = t_end;
            epoch += 1;
        };

        let final_events = if matches!(reason, StopReason::Error(_) | StopReason::BufferFull) {
            None
        } else {
            tracer.consume().ok().filter(|e| !e.is_empty())
        };
        let final_maps = (maps != last_sent_maps).then_some(maps);

        drop(tx);
        *worker_shared.done.lock().unwrap() = Some(Finished {
            reason,
            final_events,
            final_maps,
        });
    });

    match init_rx
        .recv()
        .context("collector thread exited during attach")?
    {
        Ok(initial_maps) => Ok(Collector {
            initial_maps,
            rx,
            shared,
            handle: Some(handle),
        }),
        Err(e) => {
            let _ = handle.join();
            Err(e)
        }
    }
}

fn wait_stopped(stop: &(Mutex<bool>, Condvar), timeout: Duration) -> bool {
    let (lock, cvar) = stop;
    let guard = lock.lock().unwrap();
    if *guard {
        return true;
    }
    let (guard, _) = cvar
        .wait_timeout_while(guard, timeout, |stopped| !*stopped)
        .unwrap();
    *guard
}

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
    let mut sampler = Sampler::attach(pid).with_context(|| format!("sampler to pid {pid}"))?;
    sampler.sample(&maps).context("initial sample")?;
    let deadline = duration.map(|d| Instant::now() + d);
    let expired = || deadline.is_some_and(|d| Instant::now() >= d);
    let mut builder = Builder::default();
    let mut epoch: EpochId = 0;
    let mut t_start = Time::now();

    while running() && !expired() {
        let wait = match deadline {
            Some(d) => epoch_length.min(d.saturating_duration_since(Instant::now())),
            None => epoch_length,
        };
        if wait_for_enter(wait) {
            break;
        }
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

fn print_epoch(epoch: EpochId, events: &[Event], statuses: &PageSample) {
    let (mut total, mut hot, mut cold, mut absent) = (0, 0, 0, 0);
    for (_, range) in statuses {
        match range {
            RangeStatuses::Uniform { len, status } => {
                total += *len;
                match status {
                    PageStatus::Hot => hot += *len,
                    PageStatus::Cold => cold += *len,
                    PageStatus::NotResident => absent += *len,
                    PageStatus::Unmapped => {}
                }
            }
            RangeStatuses::Mixed(v) => {
                total += v.len();
                for s in v {
                    match s {
                        PageStatus::Hot => hot += 1,
                        PageStatus::Cold => cold += 1,
                        PageStatus::NotResident => absent += 1,
                        PageStatus::Unmapped => {}
                    }
                }
            }
        }
    }
    let frees = events.iter().filter(|e| e.kind == Kind::Free).count();

    println!(
        "{:5} | allocs: {:6} frees: {:6} | total pages: {:6} | hot: {:6} cold: {:6} absent: {:6}",
        epoch,
        events.len() - frees,
        frees,
        total,
        hot,
        cold,
        absent,
    );
}
