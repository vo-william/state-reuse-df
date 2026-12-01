//! Hardware performance counters, behind one interface.
//!
//! Counts are per thread: a backend measures the thread that calls
//! `start`/`stop`. That's exact for single-threaded runs, where the tokio
//! current-thread runtime executes every task on the calling thread.

use serde::Serialize;

#[cfg(target_os = "macos")]
mod kperf;
#[cfg(target_os = "linux")]
mod linux;

/// Counter values for one measured region. `None` means the event wasn't
/// available or counters were off.
#[derive(Debug, Clone, Copy, Default, Serialize)]
pub struct CounterSample {
    pub cycles: Option<u64>,
    pub instructions: Option<u64>,
    pub l1d_misses: Option<u64>,
    pub llc_misses: Option<u64>,
}

/// Which backend and hardware events produced each column. Written to
/// `env.json`, because the "LLC" event differs between CPUs.
#[derive(Debug, Clone, Default, Serialize)]
pub struct CounterInfo {
    pub backend: String,
    pub cycles_event: Option<String>,
    pub instructions_event: Option<String>,
    pub l1d_event: Option<String>,
    pub llc_event: Option<String>,
}

pub trait CounterBackend {
    fn info(&self) -> &CounterInfo;
    /// Reset and start counting on the calling thread.
    fn start(&mut self);
    /// Stop counting and return the counts since `start`.
    fn stop(&mut self) -> CounterSample;
}

/// Used when counters are off or unavailable. Every column stays empty.
pub struct Noop(CounterInfo);

impl Noop {
    pub fn new(reason: &str) -> Self {
        Noop(CounterInfo { backend: format!("none ({reason})"), ..Default::default() })
    }
}

impl CounterBackend for Noop {
    fn info(&self) -> &CounterInfo {
        &self.0
    }
    fn start(&mut self) {}
    fn stop(&mut self) -> CounterSample {
        CounterSample::default()
    }
}

/// Open the platform's counter backend for the calling thread.
pub fn open(llc_event: Option<&str>) -> Result<Box<dyn CounterBackend>, String> {
    #[cfg(target_os = "macos")]
    {
        kperf::Kperf::open(llc_event).map(|b| Box::new(b) as Box<dyn CounterBackend>)
    }
    #[cfg(target_os = "linux")]
    {
        linux::Perf::open(llc_event).map(|b| Box::new(b) as Box<dyn CounterBackend>)
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = llc_event;
        Err("hardware counters are only supported on macOS and Linux".into())
    }
}

/// List the hardware events the platform exposes, as (name, description).
pub fn list_events() -> Result<Vec<(String, String)>, String> {
    #[cfg(target_os = "macos")]
    {
        kperf::list_events()
    }
    #[cfg(target_os = "linux")]
    {
        Ok(linux::list_events())
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        Err("hardware counters are only supported on macOS and Linux".into())
    }
}
