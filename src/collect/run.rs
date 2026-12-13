use super::{alloc::Tracer, page::Sampler};
use crate::model::{
    builder::Builder,
    types::{EpochId, Event, Kind, PageSample, PageStatus, Profile, RangeStatuses, Time},
};
use anyhow::{Context, Result, bail};
use std::{
    fs, io,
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

pub struct Drained {
    pub batches: Vec<EpochBatch>,
    pub final_tail: Option<(Vec<Event>, Option<String>)>,
    pub stop_reason: Option<StopReason>,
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

    // drain all queued epochs and, if collection has finished, any trailing events
    pub fn drain(&self) -> Drained {
        let (stop_reason, final_tail) = {
            let mut done = self.shared.done.lock().unwrap();
            match done.as_mut() {
                Some(f) => {
                    let events = f.final_events.take();
                    let maps = f.final_maps.take();
                    let tail = if events.is_some() || maps.is_some() {
                        Some((events.unwrap_or_default(), maps))
                    } else {
                        None
                    };
                    (Some(f.reason.clone()), tail)
                }
                None => (None, None),
            }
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
        Drained {
            batches,
            final_tail,
            stop_reason,
        }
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

struct TargetProc {
    stat_path: String,
    maps_path: String,
}

impl TargetProc {
    fn new(pid: i32) -> Self {
        let proc_dir = format!("/proc/{pid}");
        Self {
            stat_path: format!("{proc_dir}/stat"),
            maps_path: format!("{proc_dir}/maps"),
        }
    }

    fn is_running(&self) -> bool {
        fs::read_to_string(&self.stat_path).is_ok_and(|s| proc_stat_running(&s))
    }

    fn read_maps(&self) -> io::Result<Option<String>> {
        match fs::read_to_string(&self.maps_path) {
            Ok(m) => Ok(self.is_running().then_some(m)),
            Err(e) if is_proc_gone(&e) || !self.is_running() => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn failed_from_exit(&self) -> bool {
        !self.is_running()
            || self
                .read_maps()
                .is_ok_and(|m| m.is_none_or(|m| m.is_empty()))
    }
}

fn proc_stat_running(stat: &str) -> bool {
    let Some(after_comm) = stat.rfind(')') else {
        return false;
    };
    let mut fields = stat[after_comm + 1..].split_ascii_whitespace();
    match fields.next() {
        None | Some("X" | "x") => false,
        Some("Z") => fields
            .nth(16)
            .and_then(|n| n.parse::<u64>().ok())
            .is_some_and(|n| n > 1),
        Some(_) => true,
    }
}

fn is_proc_gone(err: &io::Error) -> bool {
    err.kind() == io::ErrorKind::NotFound || err.raw_os_error() == Some(libc::ESRCH)
}

fn attach(pid: i32) -> Result<(TargetProc, Tracer, Sampler, String)> {
    let target = TargetProc::new(pid);
    if !target.is_running() {
        bail!("process {pid} is not running");
    }
    let tracer = Tracer::attach(pid).with_context(|| format!("tracer to pid {pid}"))?;
    let Some(maps) = target.read_maps().context("reading maps")? else {
        bail!("process {pid} exited during attach");
    };
    let mut sampler = Sampler::attach(pid).with_context(|| format!("sampler to pid {pid}"))?;
    sampler.sample(&maps).context("initial sample")?;
    Ok((target, tracer, sampler, maps))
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
        let (target, tracer, mut sampler, mut maps) = match attach(pid) {
            Ok(state) => {
                if init_tx.send(Ok(state.3.clone())).is_err() {
                    return;
                }
                state
            }
            Err(e) => {
                let _ = init_tx.send(Err(e));
                return;
            }
        };

        let deadline = duration.map(|d| Instant::now() + d);
        let mut last_sent_maps = maps.clone();
        let mut epoch: EpochId = 0;
        let mut t_start = Time::now();

        let reason = loop {
            if !target.is_running() {
                break StopReason::Exited;
            }
            let wait = match deadline {
                Some(d) => {
                    let rem = d.saturating_duration_since(Instant::now());
                    if rem.is_zero() {
                        break StopReason::Duration;
                    }
                    epoch_length.min(rem)
                }
                None => epoch_length,
            };
            if wait_stopped(&worker_shared.stop, wait) {
                break StopReason::Detached;
            }

            // refresh memory map snapshot
            match target.read_maps() {
                Ok(Some(m)) if !m.is_empty() => maps = m,
                Ok(Some(_)) => {}
                Ok(None) => break StopReason::Exited,
                Err(e) => break StopReason::Error(format!("reading maps epoch {epoch}: {e}")),
            }

            // get page statuses
            let statuses = match sampler.sample(&maps) {
                Ok(statuses) => statuses,
                Err(_) if target.failed_from_exit() => break StopReason::Exited,
                Err(e) => break StopReason::Error(format!("sampling epoch {epoch}: {e}")),
            };

            // get pending events
            let events = match tracer.consume() {
                Ok(events) => events,
                Err(e) => break StopReason::Error(format!("consuming events: {e}")),
            };

            let t_end = Time::now();
            let maps_changed = maps != last_sent_maps;
            let batch = EpochBatch {
                t_start,
                t_end,
                events,
                statuses,
                maps: maps_changed.then(|| maps.clone()),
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
            if maps_changed {
                last_sent_maps.clone_from(&maps);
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
    let (target, tracer, mut sampler, mut maps) = attach(pid)?;
    let deadline = duration.map(|d| Instant::now() + d);
    let mut builder = Builder::default();
    let mut epoch: EpochId = 0;
    let mut t_start = Time::now();

    while target.is_running() {
        let wait = match deadline {
            Some(d) => {
                let rem = d.saturating_duration_since(Instant::now());
                if rem.is_zero() {
                    break;
                }
                epoch_length.min(rem)
            }
            None => epoch_length,
        };
        if wait_for_enter(wait) {
            break;
        }
        // refresh memory map snapshot
        match target.read_maps() {
            Ok(Some(m)) if !m.is_empty() => maps = m,
            Ok(Some(_)) => {}
            Ok(None) => break,
            Err(e) => return Err(e).context(format!("reading maps epoch {epoch}")),
        }

        // get page statuses
        let statuses = match sampler.sample(&maps) {
            Ok(statuses) => statuses,
            Err(_) if target.failed_from_exit() => break, // case: exiting mid-sample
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
