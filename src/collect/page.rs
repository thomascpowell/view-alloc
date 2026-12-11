use std::{
    collections::HashMap,
    fs::{File, OpenOptions},
    io::{self, Write},
    os::unix::fs::FileExt,
};

use crate::model::types::{PAGE_SIZE, PageId, PageSample, PageStatus, RangeStatuses};

/**
 * Page sampler.
 * https://docs.kernel.org/admin-guide/mm/idle_page_tracking.html
 *
 * /proc/<pid>/maps                virtual address ranges
 * /proc/<pid>/pagemap             vpns -> present bit + pfn
 * /sys/kernel/mm/page_idle/bitmap frame hot/cold data
 * /proc/<pid>/clear_refs          flush the tlb
 * */

const PAGEMAP_CHUNK_PAGES: usize = 4096;

pub struct Sampler {
    pagemap: File,
    bitmap: File,
    clear_refs: File,
    pagemap_buf: Vec<u8>,
    resident: Vec<(usize, usize, u64, u64)>,
    word_masks: HashMap<u64, u64>,
}

impl Sampler {
    pub fn attach(pid: i32) -> io::Result<Self> {
        Ok(Self {
            pagemap: File::open(format!("/proc/{pid}/pagemap"))?,
            bitmap: OpenOptions::new()
                .read(true)
                .write(true)
                .open("/sys/kernel/mm/page_idle/bitmap")?,
            clear_refs: OpenOptions::new()
                .write(true)
                .open(format!("/proc/{pid}/clear_refs"))?,
            pagemap_buf: vec![0u8; PAGEMAP_CHUNK_PAGES * 8],
            resident: Vec::new(),
            word_masks: HashMap::new(),
        })
    }

    pub fn sample(&mut self, maps: &str) -> io::Result<PageSample> {
        let mut ranges: PageSample = Vec::new();
        self.resident.clear();
        self.word_masks.clear();

        for (start, end) in heap_ranges(maps) {
            let page_count = end - start;
            if page_count == 0 {
                continue;
            }

            let range_idx = ranges.len();
            let mut has_resident = false;
            let mut done = 0usize;

            // read pagemap in fixed-size chunks (8 bytes per page)
            while done < page_count {
                let chunk_pages = (page_count - done).min(PAGEMAP_CHUNK_PAGES);
                let buf = &mut self.pagemap_buf[..chunk_pages * 8];
                self.pagemap.read_exact_at(buf, (start + done) as u64 * 8)?;

                for (j, entry) in buf.chunks_exact(8).enumerate() {
                    let entry = u64::from_ne_bytes(entry.try_into().unwrap());
                    let present_bit = entry >> 63;
                    if present_bit == 0 {
                        continue;
                    }

                    has_resident = true;
                    let pfn = entry & ((1 << 55) - 1);
                    let offset = pfn / 64 * 8;
                    let mask = 1u64 << (pfn % 64);
                    *self.word_masks.entry(offset).or_default() |= mask;
                    self.resident.push((range_idx, done + j, offset, mask));
                }

                done += chunk_pages;
            }

            let statuses = if has_resident {
                RangeStatuses::Mixed(vec![PageStatus::NotResident; page_count])
            } else {
                RangeStatuses::Uniform {
                    len: page_count,
                    status: PageStatus::NotResident,
                }
            };
            ranges.push((start, statuses));
        }

        // bitmap:
        //  read one word at a time
        //  1 bit per pfn
        //  1 = idle (since last marked)
        // overwrite each mask entry in place with the idle word we read
        for (&offset, mask) in &mut self.word_masks {
            let mut word = [0u8; 8];
            self.bitmap.read_exact_at(&mut word, offset)?;
            // mark all sampled pages in this word as idle
            self.bitmap.write_all_at(&mask.to_ne_bytes(), offset)?;
            *mask = u64::from_ne_bytes(word);
        }

        for &(range_idx, page_offset, offset, mask) in &self.resident {
            let idle = self.word_masks[&offset] & mask != 0;
            if let RangeStatuses::Mixed(v) = &mut ranges[range_idx].1 {
                v[page_offset] = if idle {
                    PageStatus::Cold
                } else {
                    PageStatus::Hot
                };
            }
        }

        for (_, statuses) in &mut ranges {
            if let RangeStatuses::Mixed(v) = statuses
                && let Some(&first) = v.first()
                && v.iter().all(|&s| s == first)
            {
                *statuses = RangeStatuses::Uniform {
                    len: v.len(),
                    status: first,
                };
            }
        }

        (&self.clear_refs).write_all(b"4")?;
        Ok(ranges)
    }
}

// get vpn ranges for heap allocations + anon rw maps
// range: [start, end)
fn heap_ranges(maps: &str) -> impl Iterator<Item = (PageId, PageId)> + '_ {
    maps.lines().filter_map(|l| {
        let mut fields = l.split_whitespace();
        let range = fields.next()?;
        let perms = fields.next()?;
        let path = fields.nth(3);
        let is_writable = perms.starts_with("rw");
        let is_anon = path.is_none();
        let is_heap = path == Some("[heap]");
        if !(is_writable && (is_anon || is_heap)) {
            return None;
        }
        let (start, end) = range.split_once('-')?;
        Some((vpn_from_address(start), vpn_from_address(end)))
    })
}

fn vpn_from_address(address: &str) -> usize {
    usize::from_str_radix(address, 16).unwrap() / PAGE_SIZE
}
