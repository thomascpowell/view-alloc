use std::collections::HashMap;

use super::types::*;

/**
 * Profile builder.
 * */

#[derive(Default)]
pub struct Builder {
    profile: Profile,
    // current mapping of base address to allocation
    live: HashMap<usize, AllocationId>,
}

impl Builder {
    pub fn epoch(
        &mut self,
        t_start: Time,
        t_end: Time,
        events: Vec<Event>,
        statuses: HashMap<PageId, PageStatus>,
    ) {
        // update epoch
        let epoch = self.profile.epochs.len();
        self.profile.epochs.push(Epoch { t_start, t_end });

        // process events
        for e in events {
            self.event(e);
        }

        for (page_id, status) in statuses {
            let page = self.profile.pages.entry(page_id).or_insert_with(|| Page {
                first_epoch: epoch,
                statuses: Vec::new(),
                allocation_ids: Vec::new(),
            });
            // unmapped for any epochs since it was last sampled
            page.statuses
                .resize(epoch - page.first_epoch, PageStatus::Unmapped);
            page.statuses.push(status);
        }
    }

    fn event(&mut self, e: Event) {
        let allocations = &mut self.profile.allocations;

        let freed = match e.kind {
            Kind::Free => Some(e.ptr),
            // previous pointer is freed now
            Kind::Realloc => Some(e.old_ptr),
            Kind::Malloc | Kind::Calloc => None,
        };

        // if freed, get that allocation and mark it freed here
        let freed = freed.and_then(|ptr| self.live.remove(&ptr));
        if let Some(id) = freed {
            allocations[id].t_freed = Some(e.ts);
        }

        if matches!(e.kind, Kind::Free) {
            return;
        }

        // not Kind::Free
        // track the new allocation
        self.live.insert(e.ptr, allocations.len());
        allocations.push(Allocation {
            instruction_address: e.caller,
            base: e.ptr,
            bound: e.ptr + e.size,
            t_allocated: e.ts,
            t_freed: None,
            realloc_of: freed,
        });
    }

    pub fn finish(mut self, events: Vec<Event>) -> Profile {
        for e in events {
            self.event(e);
        }

        let Profile {
            allocations, pages, ..
        } = &mut self.profile;

        // associate allocations with pages
        for (id, allocation) in allocations.iter().enumerate() {
            let (start, end) = allocation.page_range();
            for page_id in start..end {
                if let Some(page) = pages.get_mut(&page_id) {
                    page.allocation_ids.push(id);
                }
            }
        }

        self.profile
    }
}

pub fn now() -> Time {
    // CLOCK_MONOTONIC
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) };
    ts.tv_sec as Time * 1_000_000_000 + ts.tv_nsec as Time
}
