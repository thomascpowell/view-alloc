use addr2line::Loader;
use object::{Object, ObjectSegment};
use std::{cell::RefCell, collections::HashMap, fs, path::Path, rc::Rc};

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

struct Segment {
    off: u64,
    size: u64,
    addr: u64,
}

pub struct Loc {
    pub label: String,
    pub src: Option<(String, u32)>,
}

#[derive(Default)]
pub struct Symbolizer {
    mappings: Vec<Mapping>,
    // full path -> (loader, segments)
    loaders: RefCell<HashMap<String, Option<(Loader, Vec<Segment>)>>>,
    // caller -> resolved location cache
    cache: RefCell<HashMap<usize, Option<Rc<Loc>>>>,
}

impl Symbolizer {
    pub fn new(maps: &str) -> Self {
        Symbolizer {
            mappings: maps.lines().filter_map(parse_mapping).collect(),
            ..Default::default()
        }
    }

    pub fn update_maps(&mut self, maps: &str) {
        self.mappings = maps.lines().filter_map(parse_mapping).collect();
        self.cache.borrow_mut().retain(|_, v| v.is_some());
    }

    pub fn lookup(&self, caller: usize) -> Option<Rc<Loc>> {
        if let Some(hit) = self.cache.borrow().get(&caller) {
            return hit.clone();
        }
        let loc = self.resolve(caller).map(Rc::new);
        self.cache.borrow_mut().insert(caller, loc.clone());
        loc
    }

    fn resolve(&self, caller: usize) -> Option<Loc> {
        let pc = caller.checked_sub(1)?;
        let m = self
            .mappings
            .iter()
            .find(|m| (m.start..m.end).contains(&pc))?;
        let mut loaders = self.loaders.borrow_mut();
        let (loader, segments) = loaders
            .entry(m.path.clone())
            .or_insert_with(|| Some((Loader::new(&m.path).ok()?, load_segments(&m.path)?)))
            .as_ref()?;
        let vaddr = file_off_to_vaddr(segments, (pc - m.start + m.offset) as u64)?;

        let func = loader
            .find_symbol(vaddr)
            .map(|s| addr2line::demangle_auto(s.into(), None).into_owned());
        let src = loader
            .find_location(vaddr)
            .ok()
            .flatten()
            .and_then(|l| Some((l.file?.to_string(), l.line?)));
        let loc = src.as_ref().and_then(|(file, line)| {
            let name = Path::new(file).file_name()?.to_string_lossy();
            Some(format!("{name}:{line}"))
        });
        let label = match (loc, func) {
            (Some(loc), Some(func)) => format!("{loc} ({func})"),
            (loc, func) => loc.or(func)?,
        };
        Some(Loc { label, src })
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

fn load_segments(path: &str) -> Option<Vec<Segment>> {
    let data = fs::read(path).ok()?;
    let obj = object::File::parse(&*data).ok()?;
    Some(
        obj.segments()
            .map(|seg| {
                let (off, size) = seg.file_range();
                Segment {
                    off,
                    size,
                    addr: seg.address(),
                }
            })
            .collect(),
    )
}

fn file_off_to_vaddr(segments: &[Segment], file_off: u64) -> Option<u64> {
    segments.iter().find_map(|s| {
        (s.off..s.off + s.size)
            .contains(&file_off)
            .then(|| file_off - s.off + s.addr)
    })
}
