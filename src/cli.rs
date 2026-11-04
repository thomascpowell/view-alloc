use std::{
    cell::RefCell,
    collections::HashMap,
    env, io,
    os::unix::process::CommandExt,
    path::Path,
    process::{self, Child, Command},
    rc::Rc,
    thread,
    time::Duration,
};

use anyhow::{Context, Result, bail};

use crate::model::{
    builder::Builder,
    types::{EpochId, Event, Kind, PageStatus, Profile, Time},
};
use crate::{
    collect::{alloc::Tracer, page::Sampler},
    config,
};

const USAGE: &str =
    "usage: ra [--epoch=<ms>] (--pid=<pid> | --path=<program> | <program> [args...])";

enum Target {
    Pid(i32),
    Path(String, Vec<String>),
}

struct Args {
    epoch: u64,
    logging: bool,
    target: Target,
}

fn parse_args() -> Result<Args> {
    let mut epoch: u64 = config::EPOCH;
    let mut target: Option<Target> = None;
    let mut logging: bool = true;
    let mut args = env::args().skip(1);

    while let Some(arg) = args.next() {
        match arg.split_once('=') {
            Some(("--epoch", ms)) => epoch = ms.parse().context("invalid --epoch")?,
            Some(("--pid", pid)) => {
                target = Some(Target::Pid(pid.parse().context("invalid --pid")?))
            }
            Some(("--path", path)) => target = Some(Target::Path(path.into(), Vec::new())),
            Some(("--logging", l)) => logging = l == "true",
            _ if arg.starts_with("--") => bail!("unknown option {arg}"),
            _ => {
                target = Some(Target::Path(arg, args.collect()));
                break;
            }
        }
    }

    Ok(Args {
        logging,
        epoch,
        target: target.context("no target")?,
    })
}

fn spawn(path: &str, args: &[String]) -> io::Result<Child> {
    unsafe {
        Command::new(path)
            .args(args)
            .pre_exec(|| {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
                Ok(())
            })
            .spawn()
    }
}

pub fn print_epoch(epoch: EpochId, events: &Vec<Event>, statuses: &HashMap<usize, PageStatus>) {
    let count = |status| statuses.values().filter(|&s| *s == status).count();
    let frees = events
        .iter()
        .filter(|e| matches!(e.kind, Kind::Free))
        .count();

    println!(
        "epoch: {:5} | allocs: {:6} frees: {:6} | pages: {:6} hot: {:6} cold: {:6} not resident: {:6}",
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
    let args: Args = parse_args().unwrap_or_else(|e| {
        eprintln!("error: {e:#}\n{USAGE}");
        process::exit(2);
    });

    let (pid, mut child) = match args.target {
        // attach by existing pid
        Target::Pid(pid) => (pid, None),
        // attach by path -> spawn child
        Target::Path(path, path_args) => {
            let child = spawn(&path, &path_args).with_context(|| format!("spawning {path}"))?;
            (child.id() as i32, Some(child))
        }
    };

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

    let mut running = || match &mut child {
        // spawned child: try_wait reaps it
        Some(child) => child.try_wait().unwrap().is_none(),
        None => Path::new(&format!("/proc/{pid}")).exists(),
    };

    // profile builder
    let mut builder = Builder::default();

    let mut epoch: EpochId = 0;
    while running() {
        let t_start = Time::now();
        thread::sleep(Duration::from_millis(args.epoch));
        // get page statuses
        let statuses = match sampler.sample() {
            Ok(statuses) => statuses,
            Err(_) if !running() => break, // case of exiting mid-sample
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
