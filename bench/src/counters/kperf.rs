//! macOS backend: Apple's private kperf / kperfdata frameworks, loaded at
//! runtime. Programming the counters needs root (`sudo`).
//!
//! The call sequence follows the widely used public reverse-engineering of
//! these frameworks (e.g. ibireme's `kpc_demo.c`).

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::ptr;

use libloading::Library;

use super::{CounterBackend, CounterInfo, CounterSample};

const KPERF_PATH: &str = "/System/Library/PrivateFrameworks/kperf.framework/kperf";
const KPERFDATA_PATH: &str = "/System/Library/PrivateFrameworks/kperfdata.framework/kperfdata";

const KPC_MAX_COUNTERS: usize = 32;

const CYCLES: &str = "FIXED_CYCLES";
const INSTRUCTIONS: &str = "FIXED_INSTRUCTIONS";
const L1D_LD: &str = "L1D_CACHE_MISS_LD";
const L1D_ST: &str = "L1D_CACHE_MISS_ST";
// Apple M1 exposes no L2 or last-level (SLC) cache-miss event, so the
// `llc_misses` column stays empty unless `--llc-event` names one (for
// example L1D_CACHE_WRITEBACK, L1D->L2 traffic, or L2_TLB_MISS_DATA).

type KpepDb = c_void;
type KpepConfig = c_void;
type KpepEvent = c_void;

#[allow(non_snake_case)]
struct Api {
    _kperf: Library,
    _kperfdata: Library,
    // kperf
    kpc_set_counting: unsafe extern "C" fn(u32) -> c_int,
    kpc_set_thread_counting: unsafe extern "C" fn(u32) -> c_int,
    kpc_set_config: unsafe extern "C" fn(u32, *mut u64) -> c_int,
    kpc_get_thread_counters: unsafe extern "C" fn(u32, u32, *mut u64) -> c_int,
    kpc_force_all_ctrs_set: unsafe extern "C" fn(c_int) -> c_int,
    kpc_force_all_ctrs_get: unsafe extern "C" fn(*mut c_int) -> c_int,
    // kperfdata
    kpep_db_create: unsafe extern "C" fn(*const c_char, *mut *mut KpepDb) -> c_int,
    kpep_db_free: unsafe extern "C" fn(*mut KpepDb),
    kpep_db_events_count: unsafe extern "C" fn(*mut KpepDb, *mut usize) -> c_int,
    kpep_db_events: unsafe extern "C" fn(*mut KpepDb, *mut *mut KpepEvent, usize) -> c_int,
    kpep_db_event: unsafe extern "C" fn(*mut KpepDb, *const c_char, *mut *mut KpepEvent) -> c_int,
    kpep_event_name: unsafe extern "C" fn(*mut KpepEvent, *mut *const c_char) -> c_int,
    kpep_event_description: unsafe extern "C" fn(*mut KpepEvent, *mut *const c_char) -> c_int,
    kpep_config_create: unsafe extern "C" fn(*mut KpepDb, *mut *mut KpepConfig) -> c_int,
    kpep_config_free: unsafe extern "C" fn(*mut KpepConfig),
    kpep_config_add_event:
        unsafe extern "C" fn(*mut KpepConfig, *mut *mut KpepEvent, u32, *mut u32) -> c_int,
    kpep_config_force_counters: unsafe extern "C" fn(*mut KpepConfig) -> c_int,
    kpep_config_kpc_classes: unsafe extern "C" fn(*mut KpepConfig, *mut u32) -> c_int,
    kpep_config_kpc_count: unsafe extern "C" fn(*mut KpepConfig, *mut usize) -> c_int,
    kpep_config_kpc: unsafe extern "C" fn(*mut KpepConfig, *mut u64, usize) -> c_int,
    kpep_config_kpc_map: unsafe extern "C" fn(*mut KpepConfig, *mut usize, usize) -> c_int,
}

impl Api {
    fn load() -> Result<Api, String> {
        // SAFETY: these are system frameworks, and every symbol below is
        // given the signature it has in the reverse-engineered headers.
        unsafe {
            let kperf = Library::new(KPERF_PATH).map_err(|e| format!("load kperf: {e}"))?;
            let kperfdata =
                Library::new(KPERFDATA_PATH).map_err(|e| format!("load kperfdata: {e}"))?;
            macro_rules! sym {
                ($lib:expr, $name:ident) => {
                    *$lib
                        .get(concat!(stringify!($name), "\0").as_bytes())
                        .map_err(|e| format!("symbol {}: {e}", stringify!($name)))?
                };
            }
            Ok(Api {
                kpc_set_counting: sym!(kperf, kpc_set_counting),
                kpc_set_thread_counting: sym!(kperf, kpc_set_thread_counting),
                kpc_set_config: sym!(kperf, kpc_set_config),
                kpc_get_thread_counters: sym!(kperf, kpc_get_thread_counters),
                kpc_force_all_ctrs_set: sym!(kperf, kpc_force_all_ctrs_set),
                kpc_force_all_ctrs_get: sym!(kperf, kpc_force_all_ctrs_get),
                kpep_db_create: sym!(kperfdata, kpep_db_create),
                kpep_db_free: sym!(kperfdata, kpep_db_free),
                kpep_db_events_count: sym!(kperfdata, kpep_db_events_count),
                kpep_db_events: sym!(kperfdata, kpep_db_events),
                kpep_db_event: sym!(kperfdata, kpep_db_event),
                kpep_event_name: sym!(kperfdata, kpep_event_name),
                kpep_event_description: sym!(kperfdata, kpep_event_description),
                kpep_config_create: sym!(kperfdata, kpep_config_create),
                kpep_config_free: sym!(kperfdata, kpep_config_free),
                kpep_config_add_event: sym!(kperfdata, kpep_config_add_event),
                kpep_config_force_counters: sym!(kperfdata, kpep_config_force_counters),
                kpep_config_kpc_classes: sym!(kperfdata, kpep_config_kpc_classes),
                kpep_config_kpc_count: sym!(kperfdata, kpep_config_kpc_count),
                kpep_config_kpc: sym!(kperfdata, kpep_config_kpc),
                kpep_config_kpc_map: sym!(kperfdata, kpep_config_kpc_map),
                _kperf: kperf,
                _kperfdata: kperfdata,
            })
        }
    }

    /// Open the event database for the current CPU.
    fn db(&self) -> Result<Db<'_>, String> {
        let mut db = ptr::null_mut();
        // SAFETY: a null name selects the running CPU's database.
        let rc = unsafe { (self.kpep_db_create)(ptr::null(), &mut db) };
        if rc != 0 || db.is_null() {
            return Err(format!("kpep_db_create failed ({rc})"));
        }
        Ok(Db { api: self, ptr: db })
    }
}

struct Db<'a> {
    api: &'a Api,
    ptr: *mut KpepDb,
}

impl Db<'_> {
    fn event(&self, name: &str) -> Option<*mut KpepEvent> {
        let cname = CString::new(name).ok()?;
        let mut ev = ptr::null_mut();
        // SAFETY: db is valid; ev receives a pointer owned by the db.
        let rc = unsafe { (self.api.kpep_db_event)(self.ptr, cname.as_ptr(), &mut ev) };
        (rc == 0 && !ev.is_null()).then_some(ev)
    }
}

impl Drop for Db<'_> {
    fn drop(&mut self) {
        // SAFETY: ptr came from kpep_db_create and is freed once.
        unsafe { (self.api.kpep_db_free)(self.ptr) }
    }
}

fn cstr(p: *const c_char) -> String {
    if p.is_null() {
        String::new()
    } else {
        // SAFETY: kpep returns NUL-terminated strings owned by the db.
        unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
    }
}

pub fn list_events() -> Result<Vec<(String, String)>, String> {
    let api = Api::load()?;
    let db = api.db()?;
    let mut count = 0usize;
    // SAFETY: db is valid; the buffer holds `count` event pointers and its
    // size is passed in bytes, as the API expects.
    unsafe {
        if (api.kpep_db_events_count)(db.ptr, &mut count) != 0 {
            return Err("kpep_db_events_count failed".into());
        }
        let mut evs = vec![ptr::null_mut(); count];
        if (api.kpep_db_events)(db.ptr, evs.as_mut_ptr(), count * size_of::<*mut c_void>()) != 0 {
            return Err("kpep_db_events failed".into());
        }
        let mut out = Vec::with_capacity(count);
        for ev in evs {
            let (mut name, mut desc) = (ptr::null(), ptr::null());
            (api.kpep_event_name)(ev, &mut name);
            (api.kpep_event_description)(ev, &mut desc);
            out.push((cstr(name), cstr(desc)));
        }
        out.sort();
        Ok(out)
    }
}

/// Which raw counter slot holds each column.
#[derive(Default)]
struct Slots {
    cycles: Option<usize>,
    instructions: Option<usize>,
    l1d: Vec<usize>,
    llc: Option<usize>,
}

pub struct Kperf {
    api: Api,
    classes: u32,
    slots: Slots,
    info: CounterInfo,
    begin: [u64; KPC_MAX_COUNTERS],
}

impl Kperf {
    pub fn open(llc_override: Option<&str>) -> Result<Kperf, String> {
        let api = Api::load()?;

        // Checks for root: fails with a non-zero code otherwise.
        let mut force = 0;
        // SAFETY: plain out-parameter.
        if unsafe { (api.kpc_force_all_ctrs_get)(&mut force) } != 0 {
            return Err("kperf needs root; rerun with sudo".into());
        }

        // Pick the events: (column, event name).
        let (classes, slots, info) = {
            let db = api.db()?;
            let llc_name = match llc_override {
                Some(n) => {
                    db.event(n).ok_or_else(|| format!("unknown event {n} (see `counters --list`)"))?;
                    Some(n.to_string())
                }
                None => None,
            };
            let mut wanted: Vec<(&str, String)> = vec![("cycles", CYCLES.into()), ("instructions", INSTRUCTIONS.into())];
            for n in [L1D_LD, L1D_ST] {
                if db.event(n).is_some() {
                    wanted.push(("l1d", n.into()));
                }
            }
            if let Some(n) = &llc_name {
                wanted.push(("llc", n.clone()));
            }

            let mut cfg = ptr::null_mut();
            // SAFETY: db is valid; cfg is freed below on every path.
            if unsafe { (api.kpep_config_create)(db.ptr, &mut cfg) } != 0 || cfg.is_null() {
                return Err("kpep_config_create failed".into());
            }
            let result = (|| {
                // SAFETY: cfg and db are valid for this whole block; buffer
                // sizes are passed in bytes.
                unsafe {
                    if (api.kpep_config_force_counters)(cfg) != 0 {
                        return Err("kpep_config_force_counters failed".to_string());
                    }
                    for (_, name) in &wanted {
                        let mut ev = db.event(name).ok_or_else(|| format!("event {name} not found"))?;
                        if (api.kpep_config_add_event)(cfg, &mut ev, 0, ptr::null_mut()) != 0 {
                            return Err(format!("cannot add event {name} (too many events?)"));
                        }
                    }
                    let mut classes = 0u32;
                    let mut reg_count = 0usize;
                    let mut map = [0usize; KPC_MAX_COUNTERS];
                    let mut regs = [0u64; KPC_MAX_COUNTERS];
                    if (api.kpep_config_kpc_classes)(cfg, &mut classes) != 0
                        || (api.kpep_config_kpc_count)(cfg, &mut reg_count) != 0
                        || (api.kpep_config_kpc_map)(cfg, map.as_mut_ptr(), size_of_val(&map)) != 0
                        || (api.kpep_config_kpc)(cfg, regs.as_mut_ptr(), size_of_val(&regs)) != 0
                    {
                        return Err("reading kpep config failed".to_string());
                    }

                    // Program the hardware.
                    const CONFIGURABLE: u32 = 1 << 1;
                    if (api.kpc_force_all_ctrs_set)(1) != 0 {
                        return Err("kpc_force_all_ctrs_set failed (needs root)".to_string());
                    }
                    if classes & CONFIGURABLE != 0 && reg_count > 0 && (api.kpc_set_config)(classes, regs.as_mut_ptr()) != 0 {
                        return Err("kpc_set_config failed".to_string());
                    }
                    if (api.kpc_set_counting)(classes) != 0 || (api.kpc_set_thread_counting)(classes) != 0 {
                        return Err("enabling kpc counting failed".to_string());
                    }

                    let mut slots = Slots::default();
                    let mut info = CounterInfo { backend: "kperf".into(), ..Default::default() };
                    for (i, (col, name)) in wanted.iter().enumerate() {
                        match *col {
                            "cycles" => (slots.cycles, info.cycles_event) = (Some(map[i]), Some(name.clone())),
                            "instructions" => (slots.instructions, info.instructions_event) = (Some(map[i]), Some(name.clone())),
                            "l1d" => {
                                slots.l1d.push(map[i]);
                                info.l1d_event = Some(match info.l1d_event.take() {
                                    Some(prev) => format!("{prev}+{name}"),
                                    None => name.clone(),
                                });
                            }
                            _ => (slots.llc, info.llc_event) = (Some(map[i]), Some(name.clone())),
                        }
                    }
                    Ok((classes, slots, info))
                }
            })();
            // SAFETY: cfg came from kpep_config_create.
            unsafe { (api.kpep_config_free)(cfg) };
            result?
        };

        Ok(Kperf { api, classes, slots, info, begin: [0; KPC_MAX_COUNTERS] })
    }

    fn read(&self) -> [u64; KPC_MAX_COUNTERS] {
        let mut buf = [0u64; KPC_MAX_COUNTERS];
        // SAFETY: tid 0 = calling thread; buf holds KPC_MAX_COUNTERS slots.
        unsafe { (self.api.kpc_get_thread_counters)(0, KPC_MAX_COUNTERS as u32, buf.as_mut_ptr()) };
        buf
    }
}

impl CounterBackend for Kperf {
    fn info(&self) -> &CounterInfo {
        &self.info
    }

    fn start(&mut self) {
        self.begin = self.read();
    }

    fn stop(&mut self) -> CounterSample {
        let end = self.read();
        let d = |i: usize| end[i].wrapping_sub(self.begin[i]);
        CounterSample {
            cycles: self.slots.cycles.map(d),
            instructions: self.slots.instructions.map(d),
            l1d_misses: (!self.slots.l1d.is_empty()).then(|| self.slots.l1d.iter().map(|&i| d(i)).sum()),
            llc_misses: self.slots.llc.map(d),
        }
    }
}

impl Drop for Kperf {
    fn drop(&mut self) {
        let _ = self.classes;
        // SAFETY: releases the counters taken in `open`.
        unsafe {
            (self.api.kpc_set_counting)(0);
            (self.api.kpc_set_thread_counting)(0);
            (self.api.kpc_force_all_ctrs_set)(0);
        }
    }
}
