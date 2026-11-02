use std::{
    cell::Cell,
    env,
    os::unix::process::CommandExt,
    path::Path,
    process::{Child, Command},
    rc::Rc,
    thread,
    time::Duration,
};

use crate::model::types::PageStatus;
use crate::{
    collect::{alloc::Tracer, page::Sampler},
    config,
};

const USAGE: &str =
    "usage: ra [--epoch=<ms>] (--pid=<pid> | --path=<program> | <program> [args...])";

enum Target {
    // args pass an existing pid
    Pid(i32),
    // args pass program (and its args)
    Path(String, Vec<String>),
}

struct Args {
    epoch: u64,
    target: Target,
}

fn parse_args() -> Args {
    let mut epoch: u64 = config::EPOCH;
    let mut target: Option<Target> = None;
    let mut args = env::args().skip(1);

    while let Some(arg) = args.next() {
        match arg.split_once('=') {
            Some(("--epoch", ms)) => epoch = ms.parse().expect(USAGE),
            Some(("--pid", pid)) => target = Some(Target::Pid(pid.parse().expect(USAGE))),
            Some(("--path", path)) => target = Some(Target::Path(path.into(), Vec::new())),
            _ if arg.starts_with("--") => panic!("unknown option {arg}\n{USAGE}"),

            // bare path
            _ => {
                target = Some(Target::Path(arg, args.collect()));
                break;
            }
        }
    }

    Args {
        epoch,
        target: target.expect(USAGE),
    }
}

fn spawn(path: &str, args: &[String]) -> Child {
    unsafe {
        Command::new(path)
            .args(args)
            .pre_exec(|| {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
                Ok(())
            })
            .spawn()
    }
    .unwrap()
}

pub fn run() {
    let args: Args = parse_args();

    let (pid, mut child) = match args.target {
        // attach by existing pid
        Target::Pid(pid) => (pid, None),

        // attach by path -> spawn child
        Target::Path(path, path_args) => {
            let child = spawn(&path, &path_args);
            (child.id() as i32, Some(child))
        }
    };

    let events = Rc::new(Cell::new(0));
    let counter = events.clone();

    // ebpf allocation tracer
    let on_event = move |_| counter.set(counter.get() + 1);
    let tracer: Tracer = Tracer::attach(pid, on_event).unwrap();

    // idle page sampler
    let sampler = Sampler::attach(pid).unwrap();

    let mut running = || match &mut child {
        // spawned child: try_wait reaps it
        Some(child) => child.try_wait().unwrap().is_none(),
        None => Path::new(&format!("/proc/{pid}")).exists(),
    };
    while running() {
        thread::sleep(Duration::from_millis(args.epoch));
        tracer.consume().unwrap();

        let statuses = sampler.sample().unwrap();
        let count = |status| statuses.values().filter(|&s| *s == status).count();
        println!(
            "events {:6} hot {:6} cold {:6} not resident {:6}",
            events.get(),
            count(PageStatus::Hot),
            count(PageStatus::Cold),
            count(PageStatus::NotResident),
        );
    }
}
