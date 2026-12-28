//! One window per library.
//!
//! Two windows on the same SQLite database would not corrupt it, but they would
//! each show a stale picture of the other's writes and both would think they own
//! the same categories. So the shell takes a lock file beside the database before
//! it opens the window, and a second launch says so and exits instead of starting.
//!
//! The lock is a file holding the process id. A lock left behind by a process
//! that is no longer running is not a lock: it is reaped on the next launch.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

pub const LOCK_FILE_NAME: &str = "secondbrain.lock";

#[derive(Debug)]
pub struct Lock {
    path: PathBuf,
}

#[derive(Debug)]
pub enum Outcome {
    /// This process owns the library.
    Acquired(Lock),
    /// Another live process owns it.
    AlreadyRunning(u32),
}

impl Lock {
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

pub fn lock_path(data_dir: &Path) -> PathBuf {
    data_dir.join(LOCK_FILE_NAME)
}

pub fn acquire(data_dir: &Path) -> Result<Outcome, String> {
    fs::create_dir_all(data_dir).map_err(|e| e.to_string())?;
    let path = lock_path(data_dir);

    for attempt in 0..2 {
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(mut file) => {
                let _ = writeln!(file, "{}", std::process::id());
                return Ok(Outcome::Acquired(Lock { path }));
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                let holder = fs::read_to_string(&path)
                    .ok()
                    .and_then(|raw| raw.trim().parse::<u32>().ok());
                match holder {
                    Some(pid) if process_is_alive(pid) => {
                        return Ok(Outcome::AlreadyRunning(pid));
                    }
                    _ => {
                        // Stale: the holder is gone, so the file is not a lock.
                        let _ = fs::remove_file(&path);
                        if attempt == 1 {
                            return Err(format!(
                                "could not take the lock at {} even after removing a stale one",
                                path.display()
                            ));
                        }
                    }
                }
            }
            Err(e) => return Err(format!("could not take the lock at {}: {e}", path.display())),
        }
    }
    Err(format!("could not take the lock at {}", path.display()))
}

/// On Linux the process table is authoritative. Elsewhere, assume a lock file
/// that names a pid is live rather than risk two windows on one library.
fn process_is_alive(pid: u32) -> bool {
    let proc_root = Path::new("/proc");
    if !proc_root.exists() {
        return true;
    }
    proc_root.join(pid.to_string()).exists()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("sb-lock-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    #[test]
    fn a_second_launch_sees_the_first_one() {
        let dir = temp_dir("second");
        let first = acquire(&dir).expect("first lock");
        assert!(matches!(first, Outcome::Acquired(_)));
        match acquire(&dir).expect("second attempt") {
            Outcome::AlreadyRunning(pid) => assert_eq!(pid, std::process::id()),
            Outcome::Acquired(_) => panic!("the second launch must not get the lock"),
        }
        drop(first);
        assert!(matches!(
            acquire(&dir).expect("after release"),
            Outcome::Acquired(_)
        ));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_lock_left_by_a_dead_process_is_reaped() {
        let dir = temp_dir("stale");
        fs::write(lock_path(&dir), "4294967290\n").expect("stale lock file");
        assert!(matches!(
            acquire(&dir).expect("reap and take"),
            Outcome::Acquired(_)
        ));
        let _ = fs::remove_dir_all(&dir);
    }
}
