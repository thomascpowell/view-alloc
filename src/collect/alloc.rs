use crate::model::types::{Event, Kind, Time};
use libbpf_rs::{Link, MapCore, Object, ObjectBuilder, RingBuffer, RingBufferBuilder, UprobeOpts};
use std::{cell::RefCell, fs, io, rc::Rc};

/**
 * Allocation tracer using an eBPF.
 * */

const BPF_OBJ: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/view_alloc.bpf.o"));

// program, libc function, retprobe
const PROBES: [(&str, &str, bool); 7] = [
    ("malloc_enter", "malloc", false),
    ("malloc_exit", "malloc", true),
    ("calloc_enter", "calloc", false),
    ("calloc_exit", "calloc", true),
    ("realloc_enter", "realloc", false),
    ("realloc_exit", "realloc", true),
    ("free_enter", "free", false),
];

// mirrors struct raw_event from view_alloc.h
#[repr(C)]
struct RawEvent {
    ts: u64,
    ptr: u64,
    old_ptr: u64,
    size: u64,
    caller: u64,
    kind: u32,
}

impl From<RawEvent> for Event {
    fn from(e: RawEvent) -> Self {
        Event {
            ts: Time(e.ts),
            ptr: e.ptr as usize,
            old_ptr: e.old_ptr as usize,
            size: e.size as usize,
            caller: e.caller as usize,
            kind: match e.kind {
                1 => Kind::Malloc,
                2 => Kind::Free,
                3 => Kind::Calloc,
                4 => Kind::Realloc,
                _ => unreachable!(),
            },
        }
    }
}

pub struct Tracer {
    rb: RingBuffer<'static>,
    pending: Rc<RefCell<Vec<Event>>>,
    // from libbpf_rs, used for ownership
    // docs: The underlying program will be detached when this object is dropped if nothing else is holding a reference count
    _links: Vec<Link>,
    _obj: Object,
}

impl Tracer {
    pub fn attach(pid: i32) -> libbpf_rs::Result<Self> {
        let obj = ObjectBuilder::default().open_memory(BPF_OBJ)?.load()?;
        let libc = libc_path(pid)?;

        let mut links = Vec::new();
        for (prog, func, retprobe) in PROBES {
            let opts = UprobeOpts {
                func_name: Some(func.into()),
                retprobe,
                ..Default::default()
            };
            let prog = obj.progs_mut().find(|p| p.name() == prog).unwrap();
            links.push(prog.attach_uprobe_with_opts(pid, &libc, 0, opts)?);
        }

        let map = obj.maps().find(|m| m.name() == "events").unwrap();
        let mut builder = RingBufferBuilder::new();

        // register the callback
        let pending: Rc<RefCell<Vec<Event>>> = Rc::default();
        let sink = pending.clone();
        builder.add(&map, move |data: &[u8]| {
            let raw_event = unsafe { (data.as_ptr() as *const RawEvent).read_unaligned() };
            sink.borrow_mut().push(raw_event.into());
            return 0;
        })?;
        let rb = builder.build()?;

        Ok(Self {
            rb,
            pending,
            _links: links,
            _obj: obj,
        })
    }

    // consumes everything in the ring buffer
    pub fn consume(&self) -> libbpf_rs::Result<Vec<Event>> {
        self.rb.consume()?;
        Ok(self.pending.take())
    }
}

// find libc
fn libc_path(pid: i32) -> io::Result<String> {
    let maps = fs::read_to_string(format!("/proc/{pid}/maps"))?;
    let path = maps
        .lines()
        .find_map(|l| {
            l.split_whitespace()
                .nth(5)
                .filter(|p| p.contains("/libc.so"))
        })
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "couldn't find libc"))?;
    Ok(path.into())
}
