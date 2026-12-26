//! Explorer's Document verbs can start one process for every selected path.
//! Two per-user OS locks bound total conversion parallelism across these launches.
//! Handles drop before opening files or waiting for the result window to close.

use std::fs::{File, OpenOptions};
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[cfg(windows)]
pub fn acquire(cancel: &AtomicBool) -> io::Result<File> {
    let root = std::env::var_os("LOCALAPPDATA")
        .map(std::path::PathBuf::from)
        .filter(|root| root.is_absolute())
        .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
    let directory = root.join("Udfora");
    std::fs::create_dir_all(&directory)?;
    wait_for_slot(&directory, cancel, Duration::from_secs(10 * 60))
}

fn wait_for_slot(directory: &Path, cancel: &AtomicBool, timeout: Duration) -> io::Result<File> {
    let deadline = Instant::now() + timeout;
    if !directory.symlink_metadata()?.is_dir() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let slots = ["menu-1.lock", "menu-2.lock"].map(|name| directory.join(name));
    loop {
        if cancel.load(Ordering::Acquire) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        for path in &slots {
            if path
                .symlink_metadata()
                .is_ok_and(|m| !m.is_file() || m.len() != 0)
            {
                return Err(io::ErrorKind::InvalidData.into());
            }
            // Never truncate, write paths or delete a file another instance holds.
            let lock = OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(path)?;
            match lock.try_lock() {
                Ok(()) => return Ok(lock),
                Err(std::fs::TryLockError::WouldBlock) => {}
                Err(std::fs::TryLockError::Error(err)) => return Err(err),
            }
        }
        if Instant::now() >= deadline {
            return Err(io::ErrorKind::TimedOut.into());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simultaneous_selections_wait_until_a_slot_is_released_and_can_cancel() {
        let home = tempfile::tempdir().unwrap();
        let cancel = AtomicBool::new(false);
        let acquire = || wait_for_slot(home.path(), &cancel, Duration::ZERO);
        let first = acquire().unwrap();
        let _second = acquire().unwrap();
        assert_eq!(acquire().unwrap_err().kind(), io::ErrorKind::TimedOut);
        drop(first);
        let _third = acquire().unwrap();
        cancel.store(true, Ordering::Release);
        assert_eq!(acquire().unwrap_err().kind(), io::ErrorKind::Interrupted);
        for entry in home.path().read_dir().unwrap() {
            assert_eq!(entry.unwrap().metadata().unwrap().len(), 0);
        }
    }

    #[test]
    fn foreign_lock_file_is_left_alone() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join("menu-1.lock");
        std::fs::write(&path, "other file").unwrap();
        assert!(wait_for_slot(home.path(), &AtomicBool::new(false), Duration::ZERO).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"other file");
    }
}
