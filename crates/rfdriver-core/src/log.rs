use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

/// Log destination configurable: file or stderr only (Q18).
/// File can be truncated when it reaches a set size (Q45).
pub struct Logger {
    file: Option<PathBuf>,
    max_bytes: u64,
    lock: Mutex<()>,
}

impl Logger {
    pub fn new(file: Option<PathBuf>, max_bytes: u64) -> Self {
        Self { file, max_bytes, lock: Mutex::new(()) }
    }

    pub fn log(&self, level: &str, message: &str) {
        let secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let line = format!("[{secs}] {level} {message}\n");
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        match &self.file {
            Some(path) => {
                if self.max_bytes > 0 {
                    if let Ok(meta) = std::fs::metadata(path) {
                        if meta.len() >= self.max_bytes {
                            let _ = std::fs::write(path, b"");
                        }
                    }
                }
                if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
                    let _ = f.write_all(line.as_bytes());
                } else {
                    eprint!("{line}");
                }
            }
            None => eprint!("{line}"),
        }
    }

    pub fn info(&self, message: &str) {
        self.log("INFO", message)
    }
    pub fn warn(&self, message: &str) {
        self.log("WARN", message)
    }
    pub fn error(&self, message: &str) {
        self.log("ERROR", message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn log_file_truncates_at_limit() {
        let dir = std::env::temp_dir().join(format!("rfdriver-log-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("test.log");
        std::fs::write(&path, vec![b'x'; 100]).unwrap();
        let logger = Logger::new(Some(path.clone()), 50);
        logger.info("hello");
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("hello"));
        assert!(text.len() < 100);
        std::fs::remove_dir_all(&dir).ok();
    }
}
