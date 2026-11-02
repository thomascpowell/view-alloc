use std::collections::HashMap;

/**
 * Profile
 * Stores all data collected and derived.
 * */

struct Profile {
    epochs: Vec<Epoch>,
    events: Vec<Event>,
    allocations: Vec<Allocation>,
    pages: HashMap<PageId, Page>,
}

// CLOCK_MONOTONIC (ns)
pub type Time = u64;

// VPN
pub type PageId = usize;

// index into Profile::allocations
type AllocationId = usize;

// Time in which we sample pages
struct Epoch {
    t_start: Time,
    t_end: Time,
}

/**
 * Raw eBPF types
 * These come directly from the eBPF (see ../bpf/ra.h).
 * */

#[derive(Debug)]
pub struct Event {
    pub ts: Time,
    pub ptr: usize,
    pub old_ptr: usize,
    pub size: usize,
    pub caller: usize,
    pub kind: Kind,
}

#[derive(Debug)]
pub enum Kind {
    Malloc,
    Free,
    Calloc,
    Realloc,
}

/**
 * Allocation
 * Computed from a string of Events.
 * */

struct Allocation {
    instruction_address: usize,
    base: usize,
    bound: usize,
    t_allocated: Time,
    t_freed: Option<Time>,
    page_ids: Vec<PageId>,
}

/**
 * Page
 * Created by the userland program.
 * Statuses are collected per epoch.
 * */

struct Page {
    // padded with NotResident when new
    statuses: Vec<PageStatus>,
    allocation_ids: Vec<AllocationId>,
}

#[derive(Debug, PartialEq)]
pub enum PageStatus {
    Hot,
    Cold,
    NotResident,
    Error,
}
