use std::{
    env,
    process::{Child, Command},
    thread,
    time::Duration,
};

use crate::collect::alloc::Tracer;

pub fn run() {
    let args: Vec<String> = env::args().skip(1).collect();

    let mut child: Child = Command::new(&args[0]).args(&args[1..]).spawn().unwrap();

    let on_event = |e| println!("{e:?}");
    let tracer: Tracer = Tracer::attach(child.id() as i32, on_event).unwrap();

    while child.try_wait().unwrap().is_none() {
        thread::sleep(Duration::from_millis(100));
        tracer.consume().unwrap();
    }
}
