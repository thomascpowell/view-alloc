type Time = u64; // CLOCK_MONOTONIC ns
type PageId = usize; // vpn
type AllocationId = usize; // index into Profile::allocations
type EpochId = usize; // index into Profile::epochs

struct Profile {
    epochs: Vec<Epoch>,
    allocations: Vec<Allocation>,

    pages: HashMap<PageId, Page>,
}

// the time in which we sample all pages once
struct Epoch {
    t_start: Time,
    t_end: Time,
}

// from eBPF, per allocation call
struct Allocation {
    instruction_address: usize,
    base: usize,
    bound: usize,
    t_allocated: Time,
    t_freed: Option<Time>,
    page_ids: Vec<PageId>,
}

// from userland program, per page
struct Page {
    statuses: Vec<PageStatus>, // indexed by EpochId, padded with PageStatus::NotResident for a new page
    allocation_ids: Vec<AllocationId>,
}

enum PageStatus {
    Hot,  // accessed
    Cold, // not accessed
    NotResident,
    Error,
}
