use crate::{Config, Result, publish_retry};
use crate::git::RepoLock;
use std::{fs, io::{self, Read}, thread, time::Duration};

pub fn packet(base: &str, channel: &str, seq: u64) -> String { format!("{base}/{channel}/{seq:016}.bin") }
pub fn send_stream<R: Read + Send + 'static>(c: &Config, base: &str, channel: &str, mut input: R) -> Result<()> {
    // A blocked reader must not prevent the publisher from reporting failure.
    {
        let (tx,rx)=std::sync::mpsc::sync_channel::<io::Result<Vec<u8>>>(32);
        thread::spawn(move || {
            loop {
                let mut buf=vec![0;32768];
                match input.read(&mut buf) {
                    Ok(n)=>{ buf.truncate(n); if tx.send(Ok(buf)).is_err() || n==0 { break; } }
                    Err(e) if e.kind()==io::ErrorKind::Interrupted=>continue,
                    Err(e)=>{ let _=tx.send(Err(e)); break; }
                }
            }
        });
        let mut seq=0;
        loop {
            let first=rx.recv()??;
            let mut eof=first.is_empty();
            let mut batch=vec![(packet(base,channel,seq),first)];
            seq+=1;
            let deadline=std::time::Instant::now()+Duration::from_millis(40);
            while !eof && batch.len()<32 {
                match rx.recv_timeout(deadline.saturating_duration_since(std::time::Instant::now())) {
                    Ok(data)=>{ let data=data?; eof=data.is_empty(); batch.push((packet(base,channel,seq),data)); seq+=1; }
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout)=>break,
                    Err(e)=>return Err(e.into()),
                }
            }
            publish_retry(c,&batch)?;
            if eof { return Ok(()); }
        }
    }
}
// Read packet and terminal markers from one consistent worktree snapshot.
enum StreamState { Data(Vec<u8>), Pending, End, MissingEof }
fn stream_state(c:&Config,base:&str,channel:&str,seq:u64)->Result<StreamState> {
    let _lock=RepoLock::acquire(&c.repo)?;
    match fs::read(c.repo.join(packet(base,channel,seq))) {
        Ok(data)=>Ok(StreamState::Data(data)),
        Err(e) if e.kind()==io::ErrorKind::NotFound=>{
            if c.repo.join(base).join("orphaned").exists() { return Ok(StreamState::End); }
            if c.repo.join(base).join("exit").exists() {
                return Ok(if channel=="stdin" { StreamState::End } else { StreamState::MissingEof });
            }
            Ok(StreamState::Pending)
        }
        Err(e)=>Err(e.into()),
    }
}
pub fn receive_stream<W: io::Write>(c: &Config, base: &str, channel: &str, mut output: W) -> Result<()> {
    let mut seq=0;
    loop {
        match stream_state(c,base,channel,seq)? {
            StreamState::Data(data)=>{
                if data.is_empty() { return Ok(()); }
                if data.len()>32768 { return Err("oversized stream packet".into()); }
                output.write_all(&data)?;
                output.flush()?;
                seq+=1;
            }
            StreamState::End=>return Ok(()),
            StreamState::MissingEof=>return Err("exit marker precedes stream EOF".into()),
            StreamState::Pending=>thread::sleep(Duration::from_millis(100)),
        }
    }
}

#[cfg(test)]
#[path = "../tests/stream.rs"]
mod tests;
