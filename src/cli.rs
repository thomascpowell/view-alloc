use std::{cell::RefCell, collections::HashMap, env, path::Path, rc::Rc, thread, time::Duration};

use anyhow::{Context, Result, anyhow, bail};

use crate::model::{
    builder::Builder,
    types::{EpochId, Event, Kind, PageStatus, Profile, Time},
};
use crate::{
    collect::{alloc::Tracer, page::Sampler},
    config,
};

const USAGE: &str = "usage: ra [--epoch=<ms>] [--logging=<bool>] --pid=<pid>";

struct Args {
    epoch: u64,
    logging: bool,
    pid: i32,
}

fn parse_args() -> Result<Args> {
    let mut epoch: u64 = config::EPOCH;
    let mut pid: Option<i32> = None;
    let mut logging: bool = true;

    for arg in env::args().skip(1) {
        match arg.split_once('=') {
            Some(("--epoch", ms)) => epoch = ms.parse().context("invalid --epoch")?,
            Some(("--pid", p)) => pid = Some(p.parse().context("invalid --pid")?),
            Some(("--logging", l)) => logging = l == "true",
            _ => bail!("unknown argument {arg}"),
        }
    }

    Ok(Args {
        logging,
        epoch,
        pid: pid.context("no --pid")?,
    })
}

pub fn print_epoch(epoch: EpochId, events: &Vec<Event>, statuses: &HashMap<usize, PageStatus>) {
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

pub fn run() -> Result<()> {
    let args: Args = parse_args().map_err(|e| anyhow!("{e:#}\n{USAGE}"))?;
    let pid = args.pid;

    // event buffer
    let pending: Rc<RefCell<Vec<Event>>> = Rc::default();
    let sink = pending.clone();

    // tracer callback
    let on_event = move |e| sink.borrow_mut().push(e);

    // ebpf allocation tracer
    let tracer: Tracer =
        Tracer::attach(pid, on_event).with_context(|| format!("attaching tracer to pid {pid}"))?;

    // idle page sampler
    let sampler =
        Sampler::attach(pid).with_context(|| format!("attaching sampler to pid {pid}"))?;
    sampler.sample().context("initial sample")?;

    let proc_dir = format!("/proc/{pid}");
    let running = || Path::new(&proc_dir).exists();

    // profile builder
    let mut builder = Builder::default();

    let mut epoch: EpochId = 0;
    while running() {
        let t_start = Time::now();
        thread::sleep(Duration::from_millis(args.epoch));
        // get page statuses
        let statuses = match sampler.sample() {
            Ok(statuses) => statuses,
            Err(_) if !running() => break, // case: exiting mid-sample
            Err(e) => return Err(e).context(format!("sampling epoch {epoch}")),
        };
        // get pending events
        tracer.consume().context("consuming events")?;
        let events: Vec<Event> = pending.take();
        if args.logging {
            print_epoch(epoch, &events, &statuses);
        }
        // update builder
        builder.epoch(t_start, Time::now(), events, statuses);
        epoch += 1;
    }

    // create final profile
    tracer.consume().context("consuming events")?;
    let profile: Profile = builder.finish(pending.take());

    if args.logging {
        println!("{profile}");
    }

    Ok(())
}
