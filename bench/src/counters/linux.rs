//! Linux backend: `perf_event_open` through the `perf-event2` crate.
//! Needs `kernel.perf_event_paranoid` <= 2 (or CAP_PERFMON) for user-space
//! counting of the calling thread.

use perf_event::events::{Cache, CacheId, CacheOp, CacheResult, Hardware};
use perf_event::{Builder, Counter, Group};

use super::{CounterBackend, CounterInfo, CounterSample};

pub struct Perf {
    group: Group,
    cycles: Counter,
    instructions: Counter,
    l1d: Option<Counter>,
    llc: Option<Counter>,
    info: CounterInfo,
}

impl Perf {
    pub fn open(llc_override: Option<&str>) -> Result<Perf, String> {
        if llc_override.is_some() {
            return Err("--llc-event is only supported by the macOS backend".into());
        }
        let err = |what: &str| move |e: std::io::Error| format!("perf_event {what}: {e}");
        let mut group = Group::new().map_err(err("group"))?;
        let cycles = group.add(&Builder::new(Hardware::CPU_CYCLES)).map_err(err("cycles"))?;
        let instructions =
            group.add(&Builder::new(Hardware::INSTRUCTIONS)).map_err(err("instructions"))?;
        // Cache events are optional: some CPUs / VMs don't expose them.
        let miss = |which| Cache { which, operation: CacheOp::READ, result: CacheResult::MISS };
        let l1d = group.add(&Builder::new(miss(CacheId::L1D))).ok();
        let llc = group.add(&Builder::new(miss(CacheId::LL))).ok();
        let info = CounterInfo {
            backend: "perf_event".into(),
            cycles_event: Some("cpu-cycles".into()),
            instructions_event: Some("instructions".into()),
            l1d_event: l1d.as_ref().map(|_| "L1-dcache-load-misses".into()),
            llc_event: llc.as_ref().map(|_| "LLC-load-misses".into()),
        };
        Ok(Perf { group, cycles, instructions, l1d, llc, info })
    }
}

impl CounterBackend for Perf {
    fn info(&self) -> &CounterInfo {
        &self.info
    }

    fn start(&mut self) {
        let _ = self.group.reset();
        let _ = self.group.enable();
    }

    fn stop(&mut self) -> CounterSample {
        let _ = self.group.disable();
        match self.group.read() {
            Ok(data) => CounterSample {
                cycles: Some(data[&self.cycles]),
                instructions: Some(data[&self.instructions]),
                l1d_misses: self.l1d.as_ref().map(|c| data[c]),
                llc_misses: self.llc.as_ref().map(|c| data[c]),
            },
            Err(_) => CounterSample::default(),
        }
    }
}

pub fn list_events() -> Vec<(String, String)> {
    [
        ("cpu-cycles", "PERF_COUNT_HW_CPU_CYCLES"),
        ("instructions", "PERF_COUNT_HW_INSTRUCTIONS"),
        ("L1-dcache-load-misses", "PERF_COUNT_HW_CACHE_L1D read miss"),
        ("LLC-load-misses", "PERF_COUNT_HW_CACHE_LL read miss"),
    ]
    .into_iter()
    .map(|(a, b)| (a.to_string(), b.to_string()))
    .collect()
}
