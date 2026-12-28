//! Test tool (Linux only): count a string in a process's readable memory.
//! `memscan <pid> <prefix> <suffix>` — the needle is split so that this
//! scanner's own arguments don't contain it in one piece.

use std::{
    fs::{self, File},
    io::{Read, Seek, SeekFrom},
};

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [pid, prefix, suffix] = &args[..] else {
        anyhow::bail!("usage: memscan <pid> <prefix> <suffix>");
    };
    let needle = format!("{prefix}{suffix}").into_bytes();
    let mut mem = File::open(format!("/proc/{pid}/mem"))?;
    let (mut hits, mut total) = (0usize, 0u64);
    for line in fs::read_to_string(format!("/proc/{pid}/maps"))?.lines() {
        let mut fields = line.split_whitespace();
        let (Some(span), Some(perms)) = (fields.next(), fields.next()) else {
            continue;
        };
        if !perms.starts_with('r') || line.contains("[v") {
            continue;
        }
        let Some((lo, hi)) = span.split_once('-') else {
            continue;
        };
        let (lo, hi) = (u64::from_str_radix(lo, 16)?, u64::from_str_radix(hi, 16)?);
        let mut data = vec![0; usize::try_from(hi - lo)?];
        if mem.seek(SeekFrom::Start(lo)).is_err() || mem.read_exact(&mut data).is_err() {
            continue;
        }
        total += hi - lo;
        hits += data.windows(needle.len()).filter(|w| *w == needle).count();
    }
    println!("{hits} {total}");
    Ok(())
}
