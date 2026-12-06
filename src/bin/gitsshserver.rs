use sshovergit::*;
use std::{io::{Read,Write},os::{fd::AsRawFd,unix::process::CommandExt},process::{Command,Stdio},thread,time::Instant};

// Child does not kill or reap its process on drop.
struct SshChild(std::process::Child);
impl std::ops::Deref for SshChild {
    type Target = std::process::Child;
    fn deref(&self) -> &Self::Target { &self.0 }
}
impl std::ops::DerefMut for SshChild {
    fn deref_mut(&mut self) -> &mut Self::Target { &mut self.0 }
}
impl Drop for SshChild {
    fn drop(&mut self) {
        if !matches!(self.0.try_wait(), Ok(Some(_))) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

fn session(c: &Config, id: &str, target: &str) -> Result<()> {
    let base=format!("sessions/{id}");
    let command=String::from_utf8(read(c,&format!("{base}/connect"))?.ok_or("missing connect")?)?;
    if command.len()>MAX_COMMAND || command.contains('\0') { return Err("invalid command".into()); }
    // Durable claim: never automatically replay an ambiguous interrupted execution.
    publish(c,&format!("{base}/claimed"),b"1")?;
    if read(c,&format!("{base}/cancel"))?.is_some() {
        return publish_batch(c,&[(packet(&base,"stdout",0),vec![]),(packet(&base,"stderr",0),vec![]),(format!("{base}/exit"),b"124".to_vec())]);
    }
    let tty=read(c,&format!("{base}/tty"))?.is_some();
    let mut ssh=Command::new("ssh");
    ssh.args(["-o","EscapeChar=none"]).arg(if tty { "-tt" } else { "-T" }).args(["-o","BatchMode=yes","-o","StrictHostKeyChecking=yes","-o","ConnectTimeout=10","--"]).arg(target);
    if tty && let Some(data)=read(c,&format!("{base}/term"))? {
        let term=String::from_utf8(data)?;
        if valid_term(&term) { ssh.env("TERM",term); }
    }
    if !command.is_empty() { ssh.arg(command); }
    let mut master=None;
    if tty {
        let size=read(c,&format!("{base}/size"))?.map(|data| pty::Size::decode(&data)).transpose()?.unwrap_or(pty::Size{rows:24,cols:80});
        let (m,slave)=pty::open(size)?;
        ssh.stdin(Stdio::from(slave.try_clone()?)).stdout(Stdio::from(slave)).stderr(Stdio::piped());
        // The inner SSH process owns a controlling terminal and receives SIGWINCH.
        unsafe { ssh.pre_exec(|| {
            if libc::setsid()<0 || libc::ioctl(0,libc::TIOCSCTTY,0)<0 { return Err(std::io::Error::last_os_error()); }
            Ok(())
        }); }
        master=Some(m);
    } else {
        ssh.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    }
    let parent=std::process::id();
    // Kill the local SSH subprocess if its bridge process disappears.
    unsafe { ssh.pre_exec(move || {
        if libc::prctl(libc::PR_SET_PDEATHSIG,libc::SIGKILL)<0 { return Err(std::io::Error::last_os_error()); }
        if libc::getppid() as u32 != parent { return Err(std::io::Error::other("bridge parent disappeared")); }
        Ok(())
    }); }
    let mut child=match ssh.spawn() {
        Ok(child)=>SshChild(child),
        Err(e)=>{
            publish(c,&packet(&base,"stdout",0),b"")?;
            publish(c,&packet(&base,"stderr",0),e.to_string().as_bytes())?;
            publish(c,&packet(&base,"stderr",1),b"")?;
            return publish(c,&format!("{base}/exit"),b"255");
        }
    };
    drop(ssh);
    let (input,output):(Box<dyn Write+Send>,Box<dyn Read+Send>)=if let Some(m)=&master {
        (Box::new(m.try_clone()?),Box::new(pty::PtyReader(m.try_clone()?)))
    } else {
        (Box::new(child.stdin.take().unwrap()),Box::new(child.stdout.take().unwrap()))
    };
    let errors=child.stderr.take().unwrap();
    let ci=c.clone(); let bi=base.clone();
    thread::spawn(move || { if let Err(e)=receive_stream(&ci,&bi,"stdin",input) { eprintln!("stdin: {e}"); } });
    let co=c.clone(); let bo=base.clone();
    let out=thread::spawn(move || send_stream(&co,&bo,"stdout",output));
    let ce=c.clone(); let be=base.clone();
    let err=thread::spawn(move || send_stream(&ce,&be,"stderr",errors));
    let start=Instant::now();
    let mut resize_seq=0;
    let mut heartbeat=Heartbeat::new();
    let mut peer=PeerHeartbeat::new();
    let status=loop {
        if let Some(s)=child.try_wait()? { break s.code().unwrap_or(255); }
        if let Some(m)=&master {
            while let Some(data)=read(c,&packet(&base,"resize",resize_seq))? {
                pty::Size::decode(&data)?.apply(m.as_raw_fd())?;
                resize_seq+=1;
            }
        }
        if start.elapsed()>c.timeout || read(c,&format!("{base}/cancel"))?.is_some() || !peer.observe(c,&base,"client-heartbeat")? {
            child.kill()?;
            child.wait()?;
            break 124;
        }
        if let Err(e)=heartbeat.tick(c,&base,"server-heartbeat") { eprintln!("heartbeat: {e}"); }
        thread::sleep(c.poll);
    };
    out.join().map_err(|_| "stdout thread panicked")??;
    err.join().map_err(|_| "stderr thread panicked")??;
    publish_retry(c,&[(format!("{base}/exit"),status.to_string().into_bytes())])
}
fn run() -> Result<()> {
    let (c,target)=config()?;
    let _server_lock=server_lock(&c)?;
    let target=target.ok_or("--target USER@HOST required")?;
    if target.is_empty() || target.starts_with('-') { return Err("invalid target".into()); }
    let retention=std::env::var("GITSSH_RETENTION_SECONDS").ok().map(|v|v.parse::<u64>()).transpose()?.map(std::time::Duration::from_secs);
    let mut active=std::collections::HashMap::<String,thread::JoinHandle<()>>::new();
    loop {
        if let Err(e)=refresh(&c) {
            eprintln!("queue refresh: {e}");
            thread::sleep(c.poll);
            continue;
        }
        active.retain(|_,handle| !handle.is_finished());
        // Only one server clone may own this queue. Never replay a claimed session.
        for id in orphaned_sessions(&c)? {
            if active.contains_key(&id) { continue; }
            if let Err(e)=publish(&c,&format!("sessions/{id}/orphaned"),b"remote outcome unknown") {
                eprintln!("orphan {id}: {e}");
            }
        }
        if let Some(age)=retention {
            for id in retention_candidates(&c,age)? {
                if !active.contains_key(&id) && let Err(e)=retire_session(&c,&id) { eprintln!("retention {id}: {e}"); }
            }
        }
        for id in sessions(&c)? {
            if active.len()>=16 { break; }
            if active.contains_key(&id) { continue; }
            let cfg=c.clone(); let host=target.clone(); let sid=id.clone();
            active.insert(id,thread::spawn(move || {
                if let Err(e)=session(&cfg,&sid,&host) { eprintln!("session {sid}: {e}"); }
            }));
        }
        thread::sleep(c.poll);
    }
}
fn main() { if let Err(e)=run() { eprintln!("gitsshserver: {e}"); std::process::exit(1); } }
