//! Fixed-size adapter; preparation is outside timing and follows verified pinning.
use super::resources::{zeros, WORKER_BYTES};
use crate::workloads::{self, Kind};
use miniz_oxide::deflate::core::{
    compress, create_comp_flags_from_zip_params, CompressorOxide, TDEFLFlush, TDEFLStatus,
};
use serverbench_core::{
    v2::{Counter, WorkloadIdentity},
    Error, Result,
};
use sha2::{Digest, Sha256};
use std::hint::black_box;

pub trait Batch {
    fn execute(&mut self) -> Result<()>;
}
pub struct Prepared {
    kind: Kind,
    data: Vec<u8>,
    expected: Vec<u8>,
    output: Vec<u8>,
    decoded: Vec<u8>,
    records: Vec<u8>,
    digest: [u8; 32],
    compressor: CompressorOxide,
}
impl Prepared {
    pub fn new(kind: Kind) -> Result<Self> {
        let mut data = zeros(65536)?;
        let phrase =
            b"ServerBench deterministic CPU corpus. records: alpha beta gamma 0123456789\n";
        for (i, b) in data.iter_mut().enumerate() {
            *b = if i % 97 < 80 {
                phrase[i % phrase.len()]
            } else {
                ((i * 31 + i / 97) % 256) as u8
            };
        }
        let digest: [u8; 32] = Sha256::digest(&data).into();
        if format!("{:x}", Sha256::digest(&data)) != workloads::DATASET_SHA256 {
            return Err(checksum());
        }
        let expected = zeros(131072)?;
        let output = zeros(131072)?;
        let decoded = zeros(65536)?;
        // The pinned codec has bounded internal constructor allocations but no
        // fallible constructor API. These are included in WORKER_BYTES, outside timing.
        let compressor = CompressorOxide::new(create_comp_flags_from_zip_params(6, 0, 0));
        let mut records = Vec::new();
        records
            .try_reserve_exact(65536)
            .map_err(|_| super::resources::resource_error())?;
        records.extend_from_slice(&workloads::records());
        if records.len() as u64 != serverbench_core::v2::PREPARED_DATA_INPUT_BYTES {
            return Err(checksum());
        }
        let mut w = Self {
            kind,
            data,
            expected,
            output,
            decoded,
            records,
            digest,
            compressor,
        };
        w.compressor.reset();
        let (status, input, n) = compress(
            &mut w.compressor,
            &w.data,
            &mut w.expected,
            TDEFLFlush::Finish,
        );
        if status != TDEFLStatus::Done || input != w.data.len() {
            return Err(checksum());
        }
        w.expected.truncate(n);
        w.decompress()?;
        for k in Kind::ALL {
            w.perform(k)?;
        }
        Ok(w)
    }
    fn decompress(&mut self) -> Result<()> {
        let n = miniz_oxide::inflate::decompress_slice_iter_to_slice(
            &mut self.decoded,
            std::iter::once(self.expected.as_slice()),
            false,
            false,
        )
        .map_err(|_| checksum())?;
        if n != self.data.len() || self.decoded != self.data {
            return Err(checksum());
        }
        Ok(())
    }
    fn perform(&mut self, kind: Kind) -> Result<()> {
        let valid = match kind {
            Kind::Integer => workloads::integer() == workloads::INTEGER_CHECKSUM,
            Kind::Compression => {
                self.compressor.reset();
                let (status, input, n) = compress(
                    &mut self.compressor,
                    black_box(&self.data),
                    &mut self.output,
                    TDEFLFlush::Finish,
                );
                status == TDEFLStatus::Done
                    && input == self.data.len()
                    && self.output[..n] == self.expected
            }
            Kind::Decompression => {
                self.decompress()?;
                true
            }
            Kind::Hash => {
                let digest: [u8; 32] = Sha256::digest(black_box(&self.data)).into();
                black_box(digest) == self.digest
            }
            // JSON allocation/transform/index work is intentionally part of this
            // fixed 256-record diagnostic, with a conservative bounded budget.
            Kind::Data => workloads::process(black_box(&self.records))? == workloads::DATA_CHECKSUM,
            Kind::Mixed => {
                for k in Kind::ALL {
                    self.perform(k)?;
                }
                true
            }
        };
        if !black_box(valid) {
            return Err(checksum());
        }
        Ok(())
    }
}
impl Batch for Prepared {
    fn execute(&mut self) -> Result<()> {
        self.perform(self.kind)
    }
}
fn checksum() -> Error {
    Error::new(4, "prepared workload checksum or bounded codec failure")
}
pub fn identity(kind: Kind) -> WorkloadIdentity {
    WorkloadIdentity {
        workload_id: kind.name().into(),
        algorithm_version: 2,
        dataset_sha256: matches!(
            kind,
            Kind::Compression | Kind::Decompression | Kind::Hash | Kind::Mixed
        )
        .then(|| workloads::DATASET_SHA256.into()),
        input_bytes: Counter(
            if matches!(
                kind,
                Kind::Compression | Kind::Decompression | Kind::Hash | Kind::Mixed
            ) {
                65536
            } else if matches!(kind, Kind::Data) {
                serverbench_core::v2::PREPARED_DATA_INPUT_BYTES
            } else {
                0
            },
        ),
        working_set_bytes: Counter(WORKER_BYTES),
        units_per_batch: Counter(kind.units()),
        unit: kind.unit().into(),
        verification_policy: "prepared-known-answer-v1".into(),
        isa_backend: "portable-software-v1".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fixed_prepared_workloads_validate_and_reject_corruption() {
        let mut work = Prepared::new(Kind::Mixed).unwrap();
        for kind in Kind::ALL {
            work.perform(kind).unwrap();
            identity(kind).validate().unwrap();
        }
        work.perform(Kind::Mixed).unwrap();
        identity(Kind::Mixed).validate().unwrap();
        work.data[0] ^= 1;
        assert!(work.perform(Kind::Hash).is_err());
        assert!(work.perform(Kind::Compression).is_err());
        assert!(work.perform(Kind::Decompression).is_err());
    }
}
