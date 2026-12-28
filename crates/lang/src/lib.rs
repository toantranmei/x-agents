//! The language x-agents speaks. English is in the source; every file in `locales/` adds one more language.

mod system;

pub use x_agents_lang_macros::{t, watch};

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU8, Ordering::Relaxed};
use std::time::{Duration, Instant, SystemTime};

/// Code and own name of every language, English first.
pub const ALL: &[(&str, &str)] = x_agents_lang_macros::languages!();

watch!();

/// Place in `ALL`. English until told otherwise, so tests always read English.
static NOW: AtomicU8 = AtomicU8::new(0);

/// What `t!` asks before choosing a text.
#[inline]
pub fn current() -> u8 {
    NOW.load(Relaxed)
}

/// `vi-VN`, `vi_VN.UTF-8` and `vi` are all Vietnamese.
fn find(tag: &str) -> Option<usize> {
    let tag = tag.split(['.', '@']).next().unwrap_or_default().replace('_', "-").to_lowercase();
    let same = |wanted: &str| ALL.iter().position(|(code, _)| code.to_lowercase() == wanted);
    same(&tag).or_else(|| same(tag.split('-').next().unwrap_or_default()))
}

/// The language of the system, or English when there is no translation for it.
pub fn of_system() -> usize {
    system::tags().iter().find_map(|tag| find(tag)).unwrap_or(0)
}

fn file(home: &Path) -> PathBuf {
    home.join("language")
}

/// The code the user chose; `None` follows the system.
pub fn chosen(home: &Path) -> Option<String> {
    let code = std::fs::read_to_string(file(home)).ok()?;
    ALL.iter().find(|(known, _)| *known == code.trim()).map(|(known, _)| (*known).to_owned())
}

/// Reads the choice. Call at start.
pub fn load(home: &Path) {
    let place = chosen(home).and_then(|code| find(&code)).unwrap_or_else(of_system);
    NOW.store(place as u8, Relaxed);
}

/// Saves the choice for every x-agents program on this machine and switches this one right away.
pub fn choose(home: &Path, code: Option<&str>) -> std::io::Result<()> {
    std::fs::create_dir_all(home)?;
    // An empty file rather than none: other running programs then see that it changed.
    std::fs::write(file(home), code.unwrap_or_default())?;
    load(home);
    Ok(())
}

/// For programs that keep running: follows a choice made in another one. Cheap enough to call for every request.
pub fn follow(home: &Path) {
    static SEEN: Mutex<Option<(Instant, Option<SystemTime>)>> = Mutex::new(None);
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if seen.is_some_and(|(at, _)| at.elapsed() < Duration::from_secs(1)) {
        return;
    }
    let changed = std::fs::metadata(file(home)).and_then(|m| m.modified()).ok();
    if seen.is_none_or(|(_, before)| before != changed) {
        load(home);
    }
    *seen = Some((Instant::now(), changed));
}

#[cfg(test)]
mod tests;
