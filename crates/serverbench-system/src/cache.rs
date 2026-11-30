//! Sysfs cache context only. Never used to infer placement or workload sizes.
use crate::allocation::{list, observe};
use serverbench_core::{
    allocation::{Cache, Observation},
    v2::Counter,
};
use std::{fs, path::Path};

fn size(text: &str) -> Option<Counter> {
    let (number, factor) = match text.as_bytes().last()? {
        b'K' => (&text[..text.len() - 1], 1024u64),
        b'M' => (&text[..text.len() - 1], 1024u64.pow(2)),
        b'G' => (&text[..text.len() - 1], 1024u64.pow(3)),
        _ => (text, 1),
    };
    number
        .parse::<u64>()
        .ok()?
        .checked_mul(factor)
        .filter(|n| *n > 0)
        .map(Counter)
}
pub fn discover(root: &Path, allowed: &[u32]) -> Observation<Vec<Cache>> {
    let mut caches = Vec::new();
    for cpu in allowed {
        let base = root.join(format!("sys/devices/system/cpu/cpu{cpu}/cache"));
        let entries = match fs::read_dir(base) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => return Observation::Unreadable,
        };
        for entry in entries {
            let Ok(entry) = entry else {
                return Observation::Unreadable;
            };
            let Some(index) = entry
                .file_name()
                .to_str()
                .and_then(|n| n.strip_prefix("index"))
                .and_then(|n| n.parse::<u32>().ok())
            else {
                continue;
            };
            let path = entry.path();
            caches.push(Cache {
                cpu_id: *cpu,
                index,
                level: observe(&path.join("level"), |s| {
                    s.parse::<u32>().ok().filter(|n| *n > 0)
                }),
                kind: observe(&path.join("type"), |s| {
                    ["Data", "Instruction", "Unified"]
                        .contains(&s)
                        .then(|| s.to_owned())
                }),
                size_bytes: observe(&path.join("size"), size),
                shared_cpu_ids: observe(&path.join("shared_cpu_list"), list),
            });
        }
    }
    caches.sort_by_key(|c| (c.cpu_id, c.index));
    if caches.is_empty() {
        Observation::Unavailable
    } else {
        Observation::Known(caches)
    }
}
