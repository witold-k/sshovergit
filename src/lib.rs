use std::{fs,path::Path};

mod git;
pub use git::{publish, publish_batch, publish_retry, refresh, read, server_lock};

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
pub const MAX_COMMAND: usize = 32 * 1024;


mod config;
pub use config::{Config, config};

mod session;
pub use session::{random_id, sessions, orphaned_sessions, valid_term};

fn write_atomic(path: &Path, contents: &[u8]) -> Result<()> {
    fs::create_dir_all(path.parent().ok_or("invalid path")?)?;
    let tmp = path.with_extension(format!("tmp-{}", random_id()?));
    fs::write(&tmp, contents)?;
    fs::rename(tmp, path)?;
    Ok(())
}

mod stream;
pub use stream::{packet, send_stream, receive_stream};

pub mod pty;

pub mod heartbeat;
pub use heartbeat::{Heartbeat, PeerHeartbeat, HEARTBEAT_INTERVAL, HEARTBEAT_TIMEOUT};

mod retention;
pub use retention::{retention_candidates, retire_session, acknowledge};
use retention::{prune_retired_payloads, recover_retirement_deletions};
