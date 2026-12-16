//! Where the day's board is kept (`rocca::score::Board`, 2026-10-13): a file
//! on the session, the browser's local storage on the web. This only reads and
//! writes it, and tells the local date and time.

use rocca::score::Board;

#[cfg(not(target_arch = "wasm32"))]
fn path() -> std::path::PathBuf {
    // ROCCA_SCORES moves it, e.g. to a stick the operator keeps
    if let Ok(p) = std::env::var("ROCCA_SCORES") {
        return p.into();
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
    std::path::Path::new(&home).join(".rocca_ventosa").join("classifica_giorno.json")
}

#[cfg(not(target_arch = "wasm32"))]
pub fn load() -> Board {
    std::fs::read_to_string(path()).map(|s| Board::from_json(&s)).unwrap_or_default()
}

/// Save the list; a failure is reported, never fatal. Never from the
/// scripted game (`ROCCA_SHOT`) or the screenshots (`ROCCA_SNAP`): they play
/// as «Giulia», and would enter the session's real board.
#[cfg(not(target_arch = "wasm32"))]
pub fn save(b: &Board) -> Result<(), String> {
    if std::env::var_os("ROCCA_SHOT").is_some() || std::env::var_os("ROCCA_SNAP").is_some() {
        return Ok(());
    }
    let p = path();
    if let Some(dir) = p.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("classifica del giorno: {e}"))?;
    }
    std::fs::write(&p, b.to_json()).map_err(|e| format!("classifica del giorno: {e}"))
}

#[cfg(target_arch = "wasm32")]
const KEY: &str = "rocca_ventosa_classifica_giorno";

#[cfg(target_arch = "wasm32")]
fn storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok()?
}

#[cfg(target_arch = "wasm32")]
pub fn load() -> Board {
    storage().and_then(|s| s.get_item(KEY).ok().flatten()).map(|s| Board::from_json(&s)).unwrap_or_default()
}

#[cfg(target_arch = "wasm32")]
pub fn save(b: &Board) -> Result<(), String> {
    let s = storage().ok_or("classifica del giorno: il browser non salva dati")?;
    s.set_item(KEY, &b.to_json()).map_err(|_| "classifica del giorno: salvataggio non riuscito".to_string())
}

/// The local date (`YYYY-MM-DD`) and the seconds since the epoch: what a
/// game is stamped with, and what «today» means for the board.
#[cfg(not(target_arch = "wasm32"))]
pub fn now() -> (String, u64) {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    // the machine's own time zone, not UTC: the day ends at the local midnight
    let day = match local_ymd(secs) {
        Some((y, m, d)) => format!("{y:04}-{m:02}-{d:02}"),
        None => String::new(),
    };
    (day, secs)
}

#[cfg(all(unix, not(target_arch = "wasm32")))]
fn local_ymd(secs: u64) -> Option<(i32, i32, i32)> {
    let t = secs as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    if unsafe { libc::localtime_r(&t, &mut tm) }.is_null() {
        return None;
    }
    Some((tm.tm_year + 1900, tm.tm_mon + 1, tm.tm_mday))
}

#[cfg(windows)]
fn local_ymd(secs: u64) -> Option<(i32, i32, i32)> {
    #[repr(C)]
    #[derive(Default)]
    struct Tm {
        sec: i32,
        min: i32,
        hour: i32,
        mday: i32,
        mon: i32,
        year: i32,
        wday: i32,
        yday: i32,
        isdst: i32,
    }
    extern "C" {
        fn _localtime64_s(tm: *mut Tm, t: *const i64) -> i32;
    }
    let (t, mut tm) = (secs as i64, Tm::default());
    (unsafe { _localtime64_s(&mut tm, &t) } == 0).then_some((tm.year + 1900, tm.mon + 1, tm.mday))
}

#[cfg(target_arch = "wasm32")]
pub fn now() -> (String, u64) {
    let d = js_sys::Date::new_0();
    let day = format!("{:04}-{:02}-{:02}", d.get_full_year(), d.get_month() + 1, d.get_date());
    (day, (d.get_time() / 1000.0) as u64)
}
