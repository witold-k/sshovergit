use crate::{Result, git::{RepoLock, git, recover_rebase}};
use std::{env, fs, path::PathBuf, time::Duration};

#[derive(Clone)]
pub struct Config { pub repo: PathBuf, pub branch: String, pub poll: Duration, pub timeout: Duration }

pub fn config() -> Result<(Config, Option<String>)> {
    let c = Config { repo: env::var_os("GITSSH_REPO").map(PathBuf::from).unwrap_or_else(|| ".".into()), branch: env::var("GITSSH_BRANCH").unwrap_or_else(|_| "main".into()), poll: Duration::from_secs(2), timeout: Duration::from_secs(300) };
    let (mut c, target) = parse_options(c, env::args().skip(1))?;
    c.repo = fs::canonicalize(&c.repo)?;
    if !c.repo.join(".git").is_dir() || c.branch.starts_with('-') { return Err("invalid queue clone or branch".into()); }
    git(&c, &["check-ref-format", "--branch", &c.branch])?;
    { let _lock=RepoLock::acquire(&c.repo)?; recover_rebase(&c)?; }
    Ok((c,target))
}

fn parse_options(mut c: Config, mut args: impl Iterator<Item=String>) -> Result<(Config, Option<String>)> {
    let mut target = None;
    while let Some(k) = args.next() {
        let v = args.next().ok_or("missing option value")?;
        match k.as_str() {
            "--repo" => c.repo = v.into(),
            "--branch" => c.branch = v,
            "--poll" => c.poll = Duration::from_secs(v.parse::<u64>()?.max(1)),
            "--timeout" => c.timeout = Duration::from_secs(v.parse::<u64>()?.max(1)),
            "--target" => target = Some(v),
            _ => return Err(format!("unknown option {k}").into()),
        }
    }
    Ok((c,target))
}

#[cfg(test)]
#[path = "../tests/config.rs"]
mod tests;
