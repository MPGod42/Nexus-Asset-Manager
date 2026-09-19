use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

const CHUNK_SIZE: usize = 64 * 1024;
const SPARSE_THRESHOLD: u64 = 2 * 1024 * 1024;

/// Ultra-fast content fingerprint matching Electron `computeFastFileHash`.
/// ≤2MB: full MD5. >2MB: MD5(first 64KB + last 64KB + `_size:{n}`). Error → empty string.
pub fn compute_fast_file_hash(file_path: &Path, known_size: Option<u64>) -> String {
    let size = match known_size.filter(|s| *s > 0) {
        Some(s) => s,
        None => match std::fs::metadata(file_path) {
            Ok(m) => m.len(),
            Err(_) => return String::new(),
        },
    };

    if size == 0 {
        return "empty_0".to_string();
    }

    if size <= SPARSE_THRESHOLD {
        return match std::fs::read(file_path) {
            Ok(buf) => format!("{:x}", md5::compute(buf)),
            Err(_) => String::new(),
        };
    }

    let mut file = match File::open(file_path) {
        Ok(f) => f,
        Err(_) => return String::new(),
    };

    let mut head = vec![0u8; CHUNK_SIZE];
    let mut tail = vec![0u8; CHUNK_SIZE];
    let head_n = match file.read(&mut head) {
        Ok(n) => n,
        Err(_) => return String::new(),
    };
    let tail_pos = size.saturating_sub(CHUNK_SIZE as u64);
    if file.seek(SeekFrom::Start(tail_pos)).is_err() {
        return String::new();
    }
    let tail_n = match file.read(&mut tail) {
        Ok(n) => n,
        Err(_) => return String::new(),
    };

    let mut ctx = md5::Context::new();
    ctx.consume(&head[..head_n]);
    ctx.consume(&tail[..tail_n]);
    ctx.consume(format!("_size:{size}").as_bytes());
    format!("{:x}", ctx.compute())
}
