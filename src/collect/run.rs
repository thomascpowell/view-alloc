use super::{alloc::Tracer, page::Sampler};
use crate::model::{
    builder::Builder,
    types::{EpochId, Event, Kind, PageSample, PageStatus, Profile, RangeStatuses, Time},
};
use anyhow::{Context, Result, bail};
use std::{
    fs, io, mem,
    ops::ControlFlow,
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
    pub final_events: Vec<Event>,
    pub stop_reason: Option<StopReason>,
}

struct Finished {
    reason: StopReason,
    final_events: Vec<Event>,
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
        // read before the queue: once done is set, every epoch is already queued
        let (stop_reason, final_events) = match self.shared.done.lock().unwrap().as_mut() {
            Some(f) => (Some(f.reason.clone()), mem::take(&mut f.final_events)),
            None => (None, Vec::new()),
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
            final_events,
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

// a target with the tracer and sampler attached
struct Session {
    target: TargetProc,
    tracer: Tracer,
    sampler: Sampler,
    maps: String,
}

impl Session {
    fn attach(pid: i32) -> Result<Self> {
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
        Ok(Self {
            target,
            tracer,
            sampler,
            maps,
        })
    }

    // collect epochs until the target exits, the duration elapses, or a callback stops it
    // wait: sleeps for up to the given time, returns true to detach
    fn collect(
        &mut self,
        epoch_length: Duration,
        duration: Option<Duration>,
        wait: impl Fn(Duration) -> bool,
        mut on_epoch: impl FnMut(EpochBatch) -> ControlFlow<StopReason>,
    ) -> Result<StopReason> {
        let deadline = duration.map(|d| Instant::now() + d);
        let mut epoch: EpochId = 0;
        let mut t_start = Time::now();

        while self.target.is_running() {
            let timeout = match deadline {
                Some(d) => {
                    let rem = d.saturating_duration_since(Instant::now());
                    if rem.is_zero() {
                        return Ok(StopReason::Duration);
                    }
                    epoch_length.min(rem)
                }
                None => epoch_length,
            };
            if wait(timeout) {
                return Ok(StopReason::Detached);
            }

            let new_maps = match self.target.read_maps() {
                Ok(Some(m)) => (!m.is_empty() && m != self.maps).then_some(m),
                Ok(None) => break,
                Err(e) => return Err(e).context(format!("reading maps epoch {epoch}")),
            };
            if let Some(m) = &new_maps {
                self.maps.clone_from(m);
            }

            let statuses = match self.sampler.sample(&self.maps) {
                Ok(statuses) => statuses,
                Err(_) if self.target.failed_from_exit() => break, // case: exiting mid-sample
                Err(e) => return Err(e).context(format!("sampling epoch {epoch}")),
            };
            let events = self.tracer.consume().context("consuming events")?;

            let t_end = Time::now();
            let batch = EpochBatch {
                t_start,
                t_end,
                events,
                statuses,
                maps: new_maps,
            };
            if let ControlFlow::Break(reason) = on_epoch(batch) {
                return Ok(reason);
            }
            t_start = t_end;
            epoch += 1;
        }
        Ok(StopReason::Exited)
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
        let mut session = match Session::attach(pid) {
            Ok(session) => {
                if init_tx.send(Ok(session.maps.clone())).is_err() {
                    return;
                }
                session
            }
            Err(e) => {
                let _ = init_tx.send(Err(e));
                return;
            }
        };

        let result = session.collect(
            epoch_length,
            duration,
            |timeout| wait_stopped(&worker_shared.stop, timeout),
            |batch| {
                let batch_bytes = batch.approx_bytes();
                let prev = worker_shared
                    .pending_bytes
                    .fetch_add(batch_bytes, Ordering::AcqRel);
                if prev.saturating_add(batch_bytes) > MAX_PENDING_BYTES {
                    worker_shared
                        .pending_bytes
                        .fetch_sub(batch_bytes, Ordering::AcqRel);
                    return ControlFlow::Break(StopReason::BufferFull);
                }
                if tx.send((batch, batch_bytes)).is_err() {
                    worker_shared
                        .pending_bytes
                        .fetch_sub(batch_bytes, Ordering::AcqRel);
                    return ControlFlow::Break(StopReason::Detached);
                }
                worker_shared
                    .collected_epochs
                    .fetch_add(1, Ordering::Release);
                ControlFlow::Continue(())
            },
        );

        let (reason, final_events) = match result {
            Ok(StopReason::BufferFull) => (StopReason::BufferFull, Vec::new()),
            Ok(reason) => (reason, session.tracer.consume().unwrap_or_default()),
            Err(e) => (StopReason::Error(format!("{e:#}")), Vec::new()),
        };

        drop(tx);
        *worker_shared.done.lock().unwrap() = Some(Finished {
            reason,
            final_events,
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
    let mut session = Session::attach(pid)?;
    let mut builder = Builder::default();
    session.collect(epoch_length, duration, wait_for_enter, |batch| {
        if logging {
            let epoch = builder.profile().epochs.len();
            print_epoch(epoch, &batch.events, &batch.statuses);
        }
        builder.epoch(batch.t_start, batch.t_end, batch.events, batch.statuses);
        ControlFlow::Continue(())
    })?;

    let events = session.tracer.consume().context("consuming events")?;
    Ok(builder.finish(events))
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
