use std::{collections::HashMap, fmt::Display, ops::Range};

/**
 * Profile
 * Stores all data collected and derived.
 * */

#[derive(Default)]
pub struct Profile {
    pub epochs: Vec<Epoch>,
    pub allocations: Vec<Allocation>,
    pub pages: HashMap<PageId, Page>,
    pub maps: String,
}

impl Profile {
    // returns "average hot pages per epoch"
    pub fn hot_pages(&self) -> f64 {
        if self.epochs.is_empty() {
            return 0.0;
        }
        let hot: usize = self
            .pages
            .values()
            .map(|p| p.statuses.iter().filter(|&&s| s == PageStatus::Hot).count())
            .sum();

        hot as f64 / self.epochs.len() as f64
    }
}

impl Display for Profile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "epochs {} | average hot pages/epoch {:.1} | allocations {} | pages {}",
            self.epochs.len(),
            self.hot_pages(),
            self.allocations.len(),
            self.pages.len(),
        )
    }
}

// CLOCK_MONOTONIC (ns)
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Time(pub u64);

impl Time {
    pub fn now() -> Self {
        let mut ts = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) };
        Time(ts.tv_sec as u64 * 1_000_000_000 + ts.tv_nsec as u64)
    }
}

pub const PAGE_SIZE: usize = 4096;

// VPN
pub type PageId = usize;

// index into Profile::allocations
pub type AllocationId = usize;

// index into Profile::epochs
pub type EpochId = usize;

// Time in which we sample pages
pub struct Epoch {
    pub t_start: Time,
    pub t_end: Time,
}

/**
 * Raw eBPF types
 * These come from the eBPF (see ../bpf/view_alloc.h).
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

#[derive(Debug, PartialEq)]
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

pub struct Allocation {
    // [base, bound)
    pub base: usize,
    pub bound: usize,

    pub caller: usize,
    pub t_allocated: Time,
    pub t_freed: Option<Time>,
    pub realloc_of: Option<AllocationId>,
}

impl Allocation {
    // overlaps [t_start, t_end)
    pub fn live_between(&self, t_start: Time, t_end: Time) -> bool {
        self.t_allocated < t_end && self.t_freed.is_none_or(|t| t > t_start)
    }

    pub fn page_range(&self) -> (PageId, PageId) {
        let start = self.base / PAGE_SIZE;
        let end = self.bound.max(self.base + 1).div_ceil(PAGE_SIZE);
        (start, end)
    }
}

/**
 * Page
 * Created by the userland program.
 * Statuses are collected per epoch.
 * */

pub struct Page {
    pub first_epoch: EpochId,
    // statuses[i]: epoch first_epoch + i
    pub statuses: Vec<PageStatus>,
    // every allocation that ever covered this page
    pub allocation_ids: Vec<AllocationId>,
}

impl Page {
    pub fn statuses_in(&self, epochs: Range<EpochId>) -> &[PageStatus] {
        let start = epochs.start.saturating_sub(self.first_epoch);
        let end = epochs
            .end
            .saturating_sub(self.first_epoch)
            .min(self.statuses.len());
        self.statuses.get(start..end).unwrap_or(&[])
    }

    pub fn last_epoch(&self) -> EpochId {
        self.first_epoch + self.statuses.len() - 1
    }
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum PageStatus {
    Hot,
    Cold,
    NotResident,
    Unmapped, // not mapped/tracked
}

#[derive(Debug, Clone)]
pub enum RangeStatuses {
    Uniform { len: usize, status: PageStatus },
    Mixed(Vec<PageStatus>),
}

impl RangeStatuses {
    pub fn len(&self) -> usize {
        match self {
            RangeStatuses::Uniform { len, .. } => *len,
            RangeStatuses::Mixed(v) => v.len(),
        }
    }

    pub fn heap_bytes(&self) -> usize {
        match self {
            RangeStatuses::Uniform { .. } => 0,
            RangeStatuses::Mixed(v) => v.capacity() * std::mem::size_of::<PageStatus>(),
        }
    }
}

pub type PageSample = Vec<(PageId, RangeStatuses)>;
