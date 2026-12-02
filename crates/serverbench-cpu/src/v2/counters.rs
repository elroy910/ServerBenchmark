use super::resources::{zeros, SECOND_NS};
use serverbench_core::{Error, Result};
use std::sync::atomic::{AtomicU64, Ordering};

#[repr(align(128))]
#[derive(Default)]
pub struct LiveCounter {
    pub units: AtomicU64,
}
pub struct Counters {
    pub windows: Vec<u64>,
    pub tail: u64,
    pub units: u64,
    pub batches: u64,
    units_per_batch: u64,
    last_ns: u64,
    published_window: u64,
}
impl Counters {
    pub fn new(windows: usize, units_per_batch: u64) -> Result<Self> {
        if windows == 0 || units_per_batch == 0 {
            return Err(Error::new(4, "empty counter plan"));
        }
        Ok(Self {
            windows: zeros(windows)?,
            tail: 0,
            units: 0,
            batches: 0,
            units_per_batch,
            last_ns: 0,
            published_window: 0,
        })
    }
    /// One verified batch, assigned by completion time. [0,1s), [1s,2s), ...;
    /// completion at/after the nominal deadline belongs to the explicit tail.
    pub fn record(&mut self, completed_ns: u64, live: &LiveCounter) -> Result<()> {
        if completed_ns < self.last_ns {
            return Err(Error::new(4, "nonmonotonic worker clock"));
        }
        let add = |a: u64, b: u64| {
            a.checked_add(b)
                .ok_or_else(|| Error::new(4, "worker counter overflow"))
        };
        let index = completed_ns / SECOND_NS;
        let bucket = if index < self.windows.len() as u64 {
            &mut self.windows[index as usize]
        } else {
            &mut self.tail
        };
        let next = add(*bucket, self.units_per_batch)?;
        let units = add(self.units, self.units_per_batch)?;
        let batches = add(self.batches, 1)?;
        *bucket = next;
        self.units = units;
        self.batches = batches;
        self.last_ns = completed_ns;
        if index != self.published_window {
            live.units.store(units, Ordering::Relaxed);
            self.published_window = index;
        }
        Ok(())
    }
}
