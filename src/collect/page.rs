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
        for (start, end) in heap_ranges(self.pid)? {
            // 8 bytes (u64) per page
            let page_count = end - start;
            let total_bytes = page_count * 8;

            // get all the entries for this mapping
            let mut entries = vec![0u8; total_bytes];
            self.pagemap.read_exact_at(&mut entries, start as u64 * 8)?;

            // record statuses
            for (i, entry) in entries.chunks_exact(8).enumerate() {
                let entry = u64::from_ne_bytes(entry.try_into().unwrap());
                statuses.insert(start + i, self.status(entry)?);
            }
        }

        (&self.clear_refs).write_all(b"4")?;
        Ok(statuses)
    }

    fn status(&self, entry: u64) -> io::Result<PageStatus> {
        let present_bit = entry >> 63;
        let pfn = entry & ((1 << 55) - 1);

        if present_bit == 0 {
            return Ok(PageStatus::NotResident);
        }

        // bitmap:
        //  read one word at a time
        //  1 bit per pfn
        //  1 = idle (since last marked)

        let offset = pfn / 64 * 8;
        let mut word = [0u8; 8];
        self.bitmap.read_exact_at(&mut word, offset)?;

        // mask to this page's bit
        let mask = 1u64 << (pfn % 64);

        // mark the bit as idle
        self.bitmap.write_all_at(&mask.to_ne_bytes(), offset)?;

        let idle = u64::from_ne_bytes(word) & mask != 0;

        Ok(if idle {
            PageStatus::Cold
        } else {
            PageStatus::Hot
        })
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
