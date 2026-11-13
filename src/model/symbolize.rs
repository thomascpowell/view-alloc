use addr2line::Loader;
use object::{Object, ObjectSegment};
use std::{cell::RefCell, collections::HashMap, fs, path::Path};

/**
 * Symbolizer
 * Maps caller addresses to source locations on demand.
 * */

struct Mapping {
    start: usize,
    end: usize,
    offset: usize,
    path: String,
}

#[derive(Default)]
pub struct Symbolizer {
    mappings: Vec<Mapping>,
    // full path -> (loader, file)
    loaders: RefCell<HashMap<String, Option<(Loader, Vec<u8>)>>>,
    // caller -> display string cache
    cache: RefCell<HashMap<usize, Option<String>>>,
}

impl Symbolizer {
    pub fn new(maps: &str) -> Self {
        Symbolizer {
            mappings: maps.lines().filter_map(parse_mapping).collect(),
            ..Default::default()
        }
    }

    pub fn lookup(&self, caller: usize) -> Option<String> {
        if let Some(hit) = self.cache.borrow().get(&caller) {
            return hit.clone();
        }
        let loc = self.resolve(caller);
        self.cache.borrow_mut().insert(caller, loc.clone());
        loc
    }

    fn resolve(&self, caller: usize) -> Option<String> {
        let pc = caller.checked_sub(1)?;
        let m = self
            .mappings
            .iter()
            .find(|m| (m.start..m.end).contains(&pc))?;
        let mut loaders = self.loaders.borrow_mut();
        let (loader, data) = loaders
            .entry(m.path.clone())
            .or_insert_with(|| Some((Loader::new(&m.path).ok()?, fs::read(&m.path).ok()?)))
            .as_ref()?;
        let vaddr = file_off_to_vaddr(data, (pc - m.start + m.offset) as u64)?;

        let func = loader
            .find_symbol(vaddr)
            .map(|s| addr2line::demangle_auto(s.into(), None).into_owned());
        let loc = loader.find_location(vaddr).ok().flatten().and_then(|l| {
            let file = Path::new(l.file?).file_name()?.to_string_lossy();
            Some(format!("{file}:{}", l.line?))
        });
        match (loc, func) {
            (Some(loc), Some(func)) => Some(format!("{loc} ({func})")),
            (loc, func) => loc.or(func),
        }
    }
}

fn parse_mapping(line: &str) -> Option<Mapping> {
    let mut it = line.split_whitespace();
    let (range, _perms, offset) = (it.next()?, it.next()?, it.next()?);
    let path = it.nth(2)?;
    if !path.starts_with('/') {
        return None;
    }
    let (start, end) = range.split_once('-')?;
    Some(Mapping {
        start: usize::from_str_radix(start, 16).ok()?,
        end: usize::from_str_radix(end, 16).ok()?,
        offset: usize::from_str_radix(offset, 16).ok()?,
        path: path.into(),
    })
}

fn file_off_to_vaddr(data: &[u8], file_off: u64) -> Option<u64> {
    let obj = object::File::parse(data).ok()?;
    obj.segments().find_map(|seg| {
        let (off, size) = seg.file_range();
        (off..off + size)
            .contains(&file_off)
            .then(|| file_off - off + seg.address())
    })
}
