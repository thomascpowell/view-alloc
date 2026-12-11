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
    // allocations still missing at least one page in profile.pages: (alloc_id, missing_count)
    unlinked: Vec<(AllocationId, usize)>,
}

impl Builder {
    pub fn with_maps(maps: String) -> Self {
        Self {
            profile: Profile {
                maps,
                ..Default::default()
            },
            live: HashMap::new(),
            unlinked: Vec::new(),
        }
    }

    pub fn profile(&self) -> &Profile {
        &self.profile
    }

    pub fn set_maps(&mut self, maps: String) {
        self.profile.maps = maps;
    }

    pub fn epoch(
        &mut self,
        t_start: Time,
        t_end: Time,
        events: Vec<Event>,
        statuses: PageSample,
    ) {
        // update epoch
        let epoch = self.profile.epochs.len();
        self.profile.epochs.push(Epoch { t_start, t_end });

        // process events
        let first_new_alloc = self.profile.allocations.len();
        for e in events {
            self.event(e);
        }

        if self.profile.pages.is_empty() {
            let total_pages: usize = statuses.iter().map(|(_, r)| r.len()).sum();
            self.profile.pages.reserve(total_pages);
        }

        let mut new_pages = Vec::new();
        for (start, range) in statuses {
            match range {
                RangeStatuses::Uniform { len, status } => {
                    for i in 0..len {
                        self.push_page_status(start + i, epoch, status, &mut new_pages);
                    }
                }
                RangeStatuses::Mixed(vec) => {
                    for (i, status) in vec.into_iter().enumerate() {
                        self.push_page_status(start + i, epoch, status, &mut new_pages);
                    }
                }
            }
        }

        self.link_allocations(first_new_alloc, &mut new_pages);
    }

    fn push_page_status(
        &mut self,
        page_id: PageId,
        epoch: EpochId,
        status: PageStatus,
        new_pages: &mut Vec<PageId>,
    ) {
        let page = self.profile.pages.entry(page_id).or_insert_with(|| {
            new_pages.push(page_id);
            Page {
                first_epoch: epoch,
                statuses: Vec::new(),
                allocation_ids: Vec::new(),
            }
        });
        // unmapped for any epochs since it was last sampled
        page.statuses
            .resize(epoch - page.first_epoch, PageStatus::Unmapped);
        page.statuses.push(status);
    }

    pub fn drain_events(&mut self, events: Vec<Event>) {
        let first_new_alloc = self.profile.allocations.len();
        for e in events {
            self.event(e);
        }
        self.link_allocations(first_new_alloc, &mut []);
    }

    fn link_allocations(&mut self, first_new_alloc: usize, new_pages: &mut [PageId]) {
        let Profile {
            allocations, pages, ..
        } = &mut self.profile;

        // associate prior allocations that still have unmapped pages with newly discovered pages
        if !new_pages.is_empty() && !self.unlinked.is_empty() {
            new_pages.sort_unstable();
            self.unlinked.retain_mut(|(id, missing)| {
                let (start, end) = allocations[*id].page_range();
                let lo = new_pages.partition_point(|&p| p < start);
                for &page_id in &new_pages[lo..] {
                    if page_id >= end {
                        break;
                    }
                    pages
                        .get_mut(&page_id)
                        .expect("new page present")
                        .allocation_ids
                        .push(*id);
                    *missing -= 1;
                }
                *missing > 0
            });
        }

        // associate new allocations with all existing pages they overlap
        for (offset, allocation) in allocations[first_new_alloc..].iter().enumerate() {
            let id = first_new_alloc + offset;
            let (start, end) = allocation.page_range();
            let mut missing = 0usize;
            for page_id in start..end {
                if let Some(page) = pages.get_mut(&page_id) {
                    page.allocation_ids.push(id);
                } else {
                    missing += 1;
                }
            }
            if missing > 0 {
                self.unlinked.push((id, missing));
            }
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
            caller: e.caller,
            base: e.ptr,
            bound: e.ptr + e.size,
            t_allocated: e.ts,
            t_freed: None,
            realloc_of: freed,
        });
    }

    pub fn finish(mut self, events: Vec<Event>, maps: String) -> Profile {
        self.profile.maps = maps;
        self.drain_events(events);
        self.profile
    }
}
