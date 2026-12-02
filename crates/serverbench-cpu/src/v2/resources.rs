use serverbench_core::{Error, Result};

pub const SECOND_NS: u64 = 1_000_000_000;
pub const MAX_PHASE_NS: u64 = 86_400 * SECOND_NS;
pub const STACK_BYTES: usize = 2 * 1024 * 1024;
pub const WORKER_BYTES: u64 = serverbench_core::v2::PREPARED_WORKING_SET_BYTES;
pub const RESERVE_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_DOCUMENT_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Debug, Clone, Copy)]
pub struct ResourcePlan {
    pub workers: usize,
    pub windows: usize,
    pub required_bytes: u64,
}
impl ResourcePlan {
    pub fn new(
        workers: usize,
        duration_ns: u64,
        retained_bytes: u64,
        headroom: Option<u64>,
    ) -> Result<Self> {
        if workers == 0
            || workers > 1_048_576
            || duration_ns == 0
            || duration_ns > MAX_PHASE_NS
            || duration_ns % SECOND_NS != 0
        {
            return Err(Error::new(
                2,
                "preview phases require 1s–24h whole seconds and a positive worker count",
            ));
        }
        let windows = duration_ns / SECOND_NS;
        let output = output_bytes(workers, duration_ns)?;
        let retained = retained_bytes
            .checked_add(output)
            .ok_or_else(resource_error)?;
        if retained > MAX_DOCUMENT_BYTES {
            return Err(resource_error());
        }
        let required_bytes = (workers as u64)
            .checked_mul(WORKER_BYTES + STACK_BYTES as u64)
            .and_then(|n| n.checked_add(retained))
            .and_then(|n| n.checked_add(RESERVE_BYTES))
            .ok_or_else(resource_error)?;
        if headroom.is_none_or(|n| n < required_bytes) {
            return Err(resource_error());
        }
        Ok(Self {
            workers,
            windows: windows as usize,
            required_bytes,
        })
    }
}
pub fn output_bytes(workers: usize, duration_ns: u64) -> Result<u64> {
    (duration_ns / SECOND_NS)
        .checked_mul(
            (workers as u64)
                .checked_mul(16)
                .and_then(|n| n.checked_add(2048))
                .ok_or_else(resource_error)?,
        )
        .ok_or_else(resource_error)
}
pub fn resource_error() -> Error {
    Error::new(
        5,
        "insufficient or unavailable memory headroom for the fixed preview resource plan",
    )
}
pub fn zeros<T: Default + Clone>(len: usize) -> Result<Vec<T>> {
    let mut values = buffer(len)?;
    values.resize(len, T::default());
    Ok(values)
}
pub fn buffer<T>(capacity: usize) -> Result<Vec<T>> {
    let mut values = Vec::new();
    values
        .try_reserve_exact(capacity)
        .map_err(|_| resource_error())?;
    Ok(values)
}
