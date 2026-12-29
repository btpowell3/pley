//! How fast files are read into samples: `cargo run --release --example speed -- <file>...`, a
//! playlist's segments beside it. They are served from memory, so what is measured is the reading
//! alone, on one thread.

use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use pley_demux::{Body, Error, Fetch, Kind, Options, Result};

struct Memory(HashMap<String, Arc<[u8]>>);

impl Fetch for Memory {
    fn get(&self, url: &str, from: u64, len: Option<u64>) -> Result<Body> {
        let data = self.0.get(url).cloned().ok_or(Error::Status(404))?;
        let total = data.len() as u64;
        let mut read = Cursor::new(data);
        read.set_position(from);
        let read = Box::new(read.take(len.unwrap_or(u64::MAX)));
        Ok(Body { read, from, total: Some(total), content_type: None, url: url.to_owned() })
    }
}

fn main() {
    println!("{:<24} {:>6} {:>8} {:>8} {:>10} {:>10}", "", "MB", "MB/s", "Mbit/s", "of a core", "worst item");
    for path in std::env::args().skip(1) {
        let path = Path::new(&path);
        let folder = path.parent().expect("a file");
        let name = path.file_name().expect("a file").to_string_lossy().into_owned();
        let playlist = name.ends_with(".m3u8");
        let read = |name: &str| (name.to_owned(), std::fs::read(folder.join(name)).expect(name).into());
        let files: HashMap<String, Arc<[u8]>> = if playlist {
            let names = std::fs::read_dir(folder).expect("a folder").map(|f| f.expect("a file").file_name());
            names.map(|file| read(&file.to_string_lossy())).collect()
        } else {
            [read(&name)].into()
        };
        let bytes: usize = files.values().map(|data| data.len()).sum();
        let kind = if playlist { Kind::Hls } else { Kind::File };
        let mut best = (Duration::MAX, Duration::ZERO, 0);
        let server = Arc::new(Memory(files));
        for _ in 0..5 {
            let started = Instant::now();
            let mut demuxer =
                pley_demux::open(server.clone(), &name, kind, Options::default()).expect("a video or song");
            let (mut worst, mut last) = (Duration::ZERO, 0);
            loop {
                let before = Instant::now();
                let Some(item) = demuxer.next().expect("a sound file") else { break };
                worst = worst.max(before.elapsed());
                last = last.max(item.pts + item.duration.unwrap_or(0));
            }
            let took = started.elapsed();
            if took < best.0 {
                best = (took, worst, last);
            }
        }
        let (took, worst, last) = (best.0.as_secs_f64(), best.1, best.2 as f64 / 1e7);
        let megabytes = bytes as f64 / 1e6;
        println!(
            "{name:<24} {megabytes:>6.0} {:>8.0} {:>8.1} {:>9.2}% {:>7.2} ms",
            megabytes / took,
            megabytes * 8.0 / last,
            100.0 * took / last,
            worst.as_secs_f64() * 1e3
        );
    }
}
