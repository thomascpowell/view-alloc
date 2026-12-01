use std::{cell::OnceCell, collections::HashMap, fmt::Display, ops::Sub, time::Duration};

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
    summary: OnceCell<String>,
}

impl Profile {
    pub fn allocations_at(&self, page_id: PageId, epoch_id: EpochId) -> Vec<AllocationId> {
        let epoch = &self.epochs[epoch_id];
        let Some(page) = self.pages.get(&page_id) else {
            return Vec::new();
        };
        page.allocation_ids
            .iter()
            .copied()
            .filter(|&id| self.allocations[id].live_during(epoch))
            .collect()
    }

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
        f.write_str(self.summary.get_or_init(|| {
            format!(
                "epochs {} | average hot pages/epoch {:.1} | allocations {} | pages {}",
                self.epochs.len(),
                self.hot_pages(),
                self.allocations.len(),
                self.pages.len(),
            )
        }))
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

impl Sub for Time {
    type Output = Duration;
    fn sub(self, rhs: Self) -> Duration {
        Duration::from_nanos(self.0 - rhs.0)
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
    pub fn live_during(&self, epoch: &Epoch) -> bool {
        self.live_between(epoch.t_start, epoch.t_end)
    }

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
    pub fn status(&self, epoch: EpochId) -> PageStatus {
        epoch
            .checked_sub(self.first_epoch)
            .and_then(|i| self.statuses.get(i).copied())
            .unwrap_or(PageStatus::Unmapped)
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
