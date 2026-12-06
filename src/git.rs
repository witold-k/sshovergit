use crate::{Config, Result, HEARTBEAT_TIMEOUT, write_atomic, prune_retired_payloads, recover_retirement_deletions};
use std::{fs::{self, File, OpenOptions}, io, path::Path, process::{Command, Output}, thread, time::{Duration, Instant}};

// A lock covers local Git index/worktree operations across simultaneous SSH sessions.
pub(crate) struct RepoLock(File);
impl RepoLock {
    pub(crate) fn acquire(repo: &Path) -> Result<Self> {
        let file=OpenOptions::new().read(true).write(true).create(true).truncate(false).open(repo.join(".git/gitssh.lock"))?;
        let deadline=Instant::now()+remaining(Duration::from_secs(60));
        loop {
            match file.try_lock() {
                Ok(())=>break,
                Err(std::fs::TryLockError::WouldBlock) if Instant::now()<deadline=>thread::sleep(Duration::from_millis(20)),
                Err(e)=>return Err(format!("queue lock unavailable: {e}").into()),
            }
        }
        Ok(Self(file))
    }
}
impl Drop for RepoLock { fn drop(&mut self) { let _=self.0.unlock(); } }

// A thread-local budget covers nested Git calls and repository lock acquisition.
thread_local! { static DEADLINE: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) }; }
pub(crate) struct Budget(Option<Instant>);
impl Budget {
    pub(crate) fn new(deadline:Instant)->Self {
        Self(DEADLINE.with(|d| d.replace(Some(d.get().map_or(deadline,|old|old.min(deadline))))))
    }
}
impl Drop for Budget { fn drop(&mut self) { DEADLINE.with(|d| d.set(self.0)); } }
pub(crate) fn remaining(limit:Duration)->Duration {
    DEADLINE.with(|d| d.get().map_or(limit,|end|limit.min(end.saturating_duration_since(Instant::now()))))
}
// GNU timeout bounds Git and its transport subprocesses on Linux.
pub(crate) fn git_command(cfg:&Config)->Result<Command> {
    let mut cmd=Command::new("timeout");
    let budget=remaining(Duration::from_secs(10));
    if budget.is_zero() { return Err("Git recovery deadline expired".into()); }
    cmd.arg("--signal=KILL").arg(format!("{:.9}s",budget.as_secs_f64())).args(["git","-C"]).arg(&cfg.repo)
        .env("GIT_TERMINAL_PROMPT","0");
    Ok(cmd)
}
pub(crate) fn git(cfg: &Config, args: &[&str]) -> Result<Output> {
    let output = git_command(cfg)?.args(args).output()?;
    if !output.status.success() {
        return Err(format!("git {}: {}", args.join(" "), String::from_utf8_lossy(&output.stderr)).into());
    }
    Ok(output)
}
pub(crate) fn sync(cfg: &Config) -> Result<()> {
    recover_rebase(cfg)?;
    if let Err(e)=git(cfg, &["pull", "--rebase", "--no-autostash", "origin", &cfg.branch]) {
        recover_rebase(cfg)?;
        return Err(e);
    }
    Ok(())
}
// Never delete an index lock automatically: an external Git process may own it.
pub(crate) fn recover_rebase(cfg:&Config)->Result<()> {
    let dir=cfg.repo.join(".git");
    if dir.join("index.lock").exists() { return Err("Git index locked; inspect the queue clone before removing a stale lock".into()); }
    if dir.join("rebase-merge").exists() || dir.join("rebase-apply").exists() {
        git(cfg,&["rebase","--abort"])?;
    }
    if String::from_utf8(git(cfg,&["branch","--show-current"])?.stdout)?.trim()!=cfg.branch {
        return Err("queue branch changed; refusing recovery".into());
    }
    Ok(())
}
pub(crate) fn commit_files(cfg: &Config, paths: &[&str], message: &str) -> Result<()> {
    let mut add=vec!["add","--intent-to-add","--"]; add.extend_from_slice(paths);
    git(cfg,&add)?;
    let output = git_command(cfg)?
        .args(["-c", "user.name=gitssh", "-c", "user.email=gitssh@localhost", "commit", "-m", message, "--"]).args(paths).output()?;
    if !output.status.success() { return Err(format!("git commit: {}", String::from_utf8_lossy(&output.stderr)).into()); }
    Ok(())
}
pub(crate) fn push_pending(cfg: &Config) -> Result<()> {
    for attempt in 0..3 {
        if git(cfg, &["push", "origin", &cfg.branch]).is_ok() { return Ok(()); }
        if attempt<2 { sync(cfg)?; prune_retired_payloads(cfg)?; }
    }
    Err("unable to push after 3 retries".into())
}
pub fn publish(c: &Config, path: &str, data: &[u8]) -> Result<()> {
    publish_batch(c,&[(path.to_owned(),data.to_vec())])
}
pub fn publish_batch(c: &Config, packets: &[(String,Vec<u8>)]) -> Result<()> {
    if packets.is_empty() { return Ok(()); }
    let _lock=RepoLock::acquire(&c.repo)?;
    recover_rebase(c)?;
    let mut seen=std::collections::HashSet::new();
    for (path,data) in packets {
        if !seen.insert(path) { return Err("packet conflict: duplicate batch path".into()); }
        if let Some((base,_))=path.rsplit_once('/') {
            let session=base.split('/').take(2).collect::<Vec<_>>().join("/");
            if c.repo.join(session).join("retired").exists() {
                return Err("packet conflict: session retired".into());
            }
        }
        match fs::read(c.repo.join(path)) {
            Ok(existing) if existing!=*data => return Err(format!("packet conflict: {path}").into()),
            Ok(_) => {},
            Err(e) if e.kind()==io::ErrorKind::NotFound => {},
            Err(e) => return Err(e.into()),
        }
    }
    for (path,data) in packets {
        if !c.repo.join(path).exists() { write_atomic(&c.repo.join(path),data)?; }
    }
    // One status invocation per batch, rather than one per packet.
    let paths:Vec<&str>=packets.iter().map(|(path,_)|path.as_str()).collect();
    let mut args=vec!["status","--porcelain","--untracked-files=all","--"];
    args.extend(paths.iter().copied());
    if !git(c,&args)?.stdout.is_empty() { commit_files(c,&paths,"gitssh packet batch")?; }
    push_pending(c)
}
pub fn publish_retry(c:&Config, packets:&[(String,Vec<u8>)])->Result<()> {
    let deadline=Instant::now()+HEARTBEAT_TIMEOUT.min(c.timeout);
    let _budget=Budget::new(deadline);
    loop {
        match publish_batch(c,packets) {
            Ok(())=>return Ok(()),
            Err(e)=>{
                if e.to_string().starts_with("packet conflict:") || Instant::now()>=deadline { return Err(e); }
                eprintln!("publication retry: {e}");
                thread::sleep(c.poll.min(deadline.saturating_duration_since(Instant::now())));
                if Instant::now()>=deadline { return Err(e); }
            }
        }
    }
}

pub fn refresh(c: &Config) -> Result<()> {
    let _lock = RepoLock::acquire(&c.repo)?;
    recover_rebase(c)?;
    recover_retirement_deletions(c)?;
    sync(c)?;
    prune_retired_payloads(c)?;
    // Recover commits left locally after an interrupted push.
    let ahead=git(c,&["rev-list","--count",&format!("origin/{}..HEAD",c.branch)])?;
    if String::from_utf8(ahead.stdout)?.trim()!="0" { git(c,&["push","origin",&c.branch])?; }
    Ok(())
}
pub fn read(c: &Config, path: &str) -> Result<Option<Vec<u8>>> {
    let _lock = RepoLock::acquire(&c.repo)?;
    match fs::read(c.repo.join(path)) {
        Ok(v) => Ok(Some(v)),
        Err(e) if e.kind()==io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into())
    }
}
 // Hold a separate process-lifetime lock to prevent two workers using one clone.
pub fn server_lock(c:&Config)->Result<File> {
    let file=OpenOptions::new().read(true).write(true).create(true).truncate(false)
        .open(c.repo.join(".git/gitssh-server.lock"))?;
    file.try_lock().map_err(|e| format!("cannot acquire server lock: {e}"))?;
    Ok(file)
}


#[cfg(test)]
#[path = "../tests/git.rs"]
mod tests;
