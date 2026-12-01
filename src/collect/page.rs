use std::{
    collections::HashMap,
    fs::{self, File, OpenOptions},
    io::{self, Write},
    os::unix::fs::FileExt,
};

use crate::model::types::{PAGE_SIZE, PageId, PageStatus};

/**
 * Page sampler.
 * https://docs.kernel.org/admin-guide/mm/idle_page_tracking.html
 *
 * /proc/<pid>/maps                virtual address ranges
 * /proc/<pid>/pagemap             vpns -> present bit + pfn
 * /sys/kernel/mm/page_idle/bitmap frame hot/cold data
 * /proc/<pid>/clear_refs          flush the tlb
 * */

pub struct Sampler {
    pid: i32,
    pagemap: File,
    bitmap: File,
    clear_refs: File,
}

impl Sampler {
    pub fn attach(pid: i32) -> io::Result<Self> {
        Ok(Self {
            pid,
            pagemap: File::open(format!("/proc/{pid}/pagemap"))?,
            bitmap: OpenOptions::new()
                .read(true)
                .write(true)
                .open("/sys/kernel/mm/page_idle/bitmap")?,
            clear_refs: OpenOptions::new()
                .write(true)
                .open(format!("/proc/{pid}/clear_refs"))?,
        })
    }

    pub fn sample(&self) -> io::Result<HashMap<PageId, PageStatus>> {
        let mut statuses = HashMap::new();
        let mut resident = Vec::new();
        let mut word_masks: HashMap<u64, u64> = HashMap::new();

        for (start, end) in heap_ranges(self.pid)? {
            // 8 bytes (u64) per page
            let page_count = end - start;
            let total_bytes = page_count * 8;

            // get all the entries for this mapping
            let mut entries = vec![0u8; total_bytes];
            self.pagemap.read_exact_at(&mut entries, start as u64 * 8)?;

            for (i, entry) in entries.chunks_exact(8).enumerate() {
                let entry = u64::from_ne_bytes(entry.try_into().unwrap());
                let present_bit = entry >> 63;
                if present_bit == 0 {
                    statuses.insert(start + i, PageStatus::NotResident);
                    continue;
                }

                let pfn = entry & ((1 << 55) - 1);
                let offset = pfn / 64 * 8;
                let mask = 1u64 << (pfn % 64);
                *word_masks.entry(offset).or_default() |= mask;
                resident.push((start + i, offset, mask));
            }
        }

        // bitmap:
        //  read one word at a time
        //  1 bit per pfn
        //  1 = idle (since last marked)
        let mut idle_words = HashMap::with_capacity(word_masks.len());
        for (offset, mask) in word_masks {
            let mut word = [0u8; 8];
            self.bitmap.read_exact_at(&mut word, offset)?;
            // mark all sampled pages in this word as idle
            self.bitmap.write_all_at(&mask.to_ne_bytes(), offset)?;
            idle_words.insert(offset, u64::from_ne_bytes(word));
        }

        for (page_id, offset, mask) in resident {
            let idle = idle_words[&offset] & mask != 0;
            statuses.insert(
                page_id,
                if idle {
                    PageStatus::Cold
                } else {
                    PageStatus::Hot
                },
            );
        }

        (&self.clear_refs).write_all(b"4")?;
        Ok(statuses)
    }
}

// get vpn ranges for heap allocations + anon rw maps
// range: [start, end)
fn heap_ranges(pid: i32) -> io::Result<Vec<(PageId, PageId)>> {
    let maps = fs::read_to_string(format!("/proc/{pid}/maps"))?;
    Ok(maps
        .lines()
        .map(|l| l.split_whitespace().collect::<Vec<_>>())
        .filter(|f| {
            let path = f.get(5);
            let is_writable = f[1].starts_with("rw");
            let is_anon = path.is_none();
            let is_heap = path == Some(&"[heap]");
            is_writable && (is_anon || is_heap)
        })
        .map(|f| {
            let (start, end) = f[0].split_once('-').unwrap();
            (vpn_from_address(start), vpn_from_address(end))
        })
        .collect())
}

fn vpn_from_address(address: &str) -> usize {
    usize::from_str_radix(address, 16).unwrap() / PAGE_SIZE
}
