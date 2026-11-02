use std::{
    cell::Cell,
    env,
    os::unix::process::CommandExt,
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

pub fn run() {
    let args: Vec<String> = env::args().skip(1).collect();

    let mut child: Child = unsafe {
        Command::new(&args[0])
            .args(&args[1..])
            .pre_exec(|| {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
                Ok(())
            })
            .spawn()
    }
    .unwrap();

    let pid = child.id() as i32;

    let events = Rc::new(Cell::new(0));
    let counter = events.clone();

    let on_event = move |_| counter.set(counter.get() + 1);
    let tracer: Tracer = Tracer::attach(pid, on_event).unwrap();
    let sampler = Sampler::attach(pid).unwrap();

    while child.try_wait().unwrap().is_none() {
        thread::sleep(Duration::from_millis(config::EPOCH));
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
