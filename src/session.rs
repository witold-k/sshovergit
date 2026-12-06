use crate::{Config, Result};
use crate::git::RepoLock;
use std::{fs::{self, File}, io::Read};

pub fn random_id() -> Result<String> {
    let mut bytes = [0u8; 16];
    File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(hex(&bytes))
}
fn hex(data: &[u8]) -> String {
    const DIGITS: &[u8;16] = b"0123456789abcdef";
    let mut output = String::with_capacity(data.len() * 2);
    for &byte in data { output.push(DIGITS[(byte >> 4) as usize] as char); output.push(DIGITS[(byte & 15) as usize] as char); }
    output
}
pub fn sessions(c: &Config) -> Result<Vec<String>> {
    let _lock=RepoLock::acquire(&c.repo)?;
    let mut ids=Vec::new();
    let dir=c.repo.join("sessions");
    if dir.exists() {
        for entry in fs::read_dir(dir)? {
            let e=entry?;
            let id=e.file_name().to_string_lossy().into_owned();
            if id.len()==32 && id.bytes().all(|b| b.is_ascii_hexdigit()) && e.path().join("connect").is_file() && !e.path().join("claimed").exists() && !e.path().join("orphaned").exists() && !e.path().join("exit").exists() { ids.push(id); }
        }
    }
    Ok(ids)
}


pub fn valid_term(term: &str) -> bool {
    !term.is_empty() && term.len()<=128 && term.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_+.".contains(&b))
}

pub fn orphaned_sessions(c:&Config)->Result<Vec<String>> {
    let _lock=RepoLock::acquire(&c.repo)?;
    let mut ids=Vec::new();
    let dir=c.repo.join("sessions");
    if dir.exists() {
        for entry in fs::read_dir(dir)? {
            let e=entry?;
            let id=e.file_name().to_string_lossy().into_owned();
            let p=e.path();
            if id.len()==32 && id.bytes().all(|b| b.is_ascii_hexdigit())
                && p.join("claimed").is_file() && !p.join("exit").exists()
                && !p.join("orphaned").exists() { ids.push(id); }
        }
    }
    Ok(ids)
}

#[cfg(test)]
#[path = "../tests/session.rs"]
mod tests;
