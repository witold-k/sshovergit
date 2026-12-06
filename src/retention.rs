use crate::{Config, Result, HEARTBEAT_TIMEOUT, write_atomic, publish_retry};
use crate::git::{RepoLock, Budget, git, recover_rebase, commit_files, push_pending};
use std::{fs, time::{Duration, Instant}};

// Retain terminal markers permanently; only acknowledged payloads are eligible.
pub fn retention_candidates(c:&Config, age:Duration)->Result<Vec<String>> {
    let _lock=RepoLock::acquire(&c.repo)?;
    let mut ids=Vec::new();
    let now=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_secs();
    let dir=c.repo.join("sessions");
    if !dir.exists() { return Ok(ids); }
    for entry in fs::read_dir(dir)? {
        let e=entry?;
        let id=e.file_name().to_string_lossy().into_owned();
        let p=e.path();
        if id.len()!=32 || !id.bytes().all(|b|b.is_ascii_hexdigit()) || !e.file_type()?.is_dir()
            || !p.join("exit").is_file() || !p.join("claimed").is_file() { continue; }
        if p.join("retired").exists() && !payload_names().iter().any(|name|p.join(name).exists()) && git(c,&["ls-tree","-r","--name-only","HEAD","--",&format!("sessions/{id}")])?.stdout.split(|b|*b==b'\n').all(|line| !payload_names().iter().any(|name|line.starts_with(format!("sessions/{id}/{name}").as_bytes()))) { continue; }
        if let Ok(data)=fs::read_to_string(p.join("ack"))
            && let Ok(stamp)=data.parse::<u64>()
            && now.checked_sub(stamp).is_some_and(|elapsed|elapsed>=age.as_secs()) {
            ids.push(id);
        }
    }
    Ok(ids)
}
fn payload_names()->[&'static str;11] {
    ["connect","tty","term","size","stdin","stdout","stderr","resize","client-heartbeat","server-heartbeat","cancel"]
}
// Delete only known payload paths, retaining terminal markers and acknowledgement.
// A retirement commit is published before deletion, so refreshed writers stop.
// Recover only staged deletions belonging to already retired sessions.
// Reconcile late packets after rebasing onto a retirement marker.
pub(crate) fn prune_retired_payloads(c:&Config)->Result<()> {
    let output=git(c,&["ls-files","-z","--","sessions"])?;
    let names=String::from_utf8(output.stdout)?;
    let mut paths=Vec::new();
    for path in names.split('\0').filter(|p|!p.is_empty()) {
        let parts:Vec<_>=path.split('/').collect();
        if parts.len()<3 || parts[0]!="sessions" || parts[1].len()!=32
            || !parts[1].bytes().all(|b|b.is_ascii_hexdigit())
            || !payload_names().contains(&parts[2]) { continue; }
        let base=c.repo.join("sessions").join(parts[1]);
        if ["retired","claimed","exit","ack"].iter().all(|name|base.join(name).is_file()) {
            paths.push(path);
        }
    }
    if !paths.is_empty() {
        let mut args=vec!["rm","--ignore-unmatch","--"];
        args.extend(paths.iter().copied());
        git(c,&args)?;
        recover_retirement_deletions(c)?;
    }
    Ok(())
}
pub(crate) fn recover_retirement_deletions(c:&Config)->Result<()> {
    let output=git(c,&["diff","--cached","--diff-filter=D","--name-only","-z"])?;
    let names=String::from_utf8(output.stdout)?;
    let mut paths=Vec::new();
    for path in names.split('\0').filter(|p|!p.is_empty()) {
        let parts:Vec<_>=path.split('/').collect();
        if parts.len()<3 || parts[0]!="sessions" || parts[1].len()!=32
            || !parts[1].bytes().all(|b|b.is_ascii_hexdigit())
            || !payload_names().contains(&parts[2]) { continue; }
        let base=c.repo.join("sessions").join(parts[1]);
        if ["retired","claimed","exit","ack"].iter().all(|name|base.join(name).is_file())
            && !c.repo.join(path).exists() {
            paths.push(path);
        }
    }
    if !paths.is_empty() {
        let mut args=vec!["-c","user.name=gitssh","-c","user.email=gitssh@localhost","commit","-m","gitssh recover retired payload deletion","--"];
        args.extend(paths);
        git(c,&args)?;
    }
    Ok(())
}
pub fn retire_session(c:&Config,id:&str)->Result<()> {
    if id.len()!=32 || !id.bytes().all(|b|b.is_ascii_hexdigit()) { return Err("invalid session id".into()); }
    let base=format!("sessions/{id}");
    let _lock=RepoLock::acquire(&c.repo)?;
    let _budget=Budget::new(Instant::now()+HEARTBEAT_TIMEOUT.min(c.timeout));
    recover_rebase(c)?;
    let p=c.repo.join(&base);
    if !p.join("claimed").is_file() || !p.join("exit").is_file() || !p.join("ack").is_file() {
        return Err("session not acknowledged".into());
    }
    let marker=format!("{base}/retired");
    if !p.join("retired").exists() { write_atomic(&p.join("retired"),b"1")?; }
    if !git(c,&["status","--porcelain","--",&marker])?.stdout.is_empty() {
        commit_files(c,&[&marker],"gitssh retire session")?;
    }
    // Finish an interrupted deletion before trying to rebase/push again.
    let paths:Vec<String>=payload_names()
        .iter().map(|name|format!("{base}/{name}")).collect();
    let mut pending=vec!["diff","--cached","--name-only","--"];
    pending.extend(paths.iter().map(String::as_str));
    if git(c,&pending)?.stdout.is_empty() { push_pending(c)?; }
    let mut args=vec!["rm","-r","--ignore-unmatch","--"];
    args.extend(paths.iter().map(String::as_str));
    git(c,&args)?;
    let mut status=vec!["diff","--cached","--name-only","--"];
    status.extend(paths.iter().map(String::as_str));
    if !git(c,&status)?.stdout.is_empty() {
        let mut args=vec!["-c","user.name=gitssh","-c","user.email=gitssh@localhost","commit","-m","gitssh remove retired payload","--"];
        // Only paths with staged deletions are passed to commit.
        let deleted=git(c,&status)?;
        let names=String::from_utf8(deleted.stdout)?;
        args.extend(names.lines());
        git(c,&args)?;
    }
    push_pending(c)
}
pub fn acknowledge(c:&Config,base:&str)->Result<()> {
    let stamp=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_secs();
    publish_retry(c,&[(format!("{base}/ack"),stamp.to_string().into_bytes())])
}

#[cfg(test)]
#[path = "../tests/retention.rs"]
mod tests;
