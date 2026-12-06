use sshovergit::*;
use std::{env,io,thread,time::Instant};

struct Terminal(String);
impl Terminal {
    fn raw() -> Result<Self> {
        use std::process::{Command,Stdio};
        let saved=Command::new("stty").arg("-g").stdin(Stdio::inherit()).output()?;
        if !saved.status.success() { return Err("cannot read terminal settings".into()); }
        let guard=Self(String::from_utf8(saved.stdout)?.trim().to_owned());
        if !Command::new("stty").args(["raw","-echo"]).status()?.success() { return Err("cannot set raw terminal".into()); }
        Ok(guard)
    }
}
impl Drop for Terminal {
    fn drop(&mut self) { let _=std::process::Command::new("stty").arg(&self.0).status(); }
}

fn run() -> Result<i32> {
    let (c, target)=config()?;
    if target.is_some() { return Err("--target belongs to gitsshserver".into()); }
    let command=env::var("SSH_ORIGINAL_COMMAND").unwrap_or_default();
    let tty=env::var_os("SSH_TTY").is_some();
    let _terminal=if tty { Some(Terminal::raw()?) } else { None };
    if command.len()>MAX_COMMAND || command.contains('\0') { return Err("invalid command".into()); }
    let base=format!("sessions/{}",random_id()?);
    let mut setup=vec![(format!("{base}/connect"),command.into_bytes())];
    if tty {
        setup.push((format!("{base}/tty"),b"1".to_vec()));
        if let Ok(term)=env::var("TERM")
            && valid_term(&term) {
            setup.push((format!("{base}/term"),term.into_bytes()));
        }
    }
    let mut size=if tty { pty::Size::read(0).ok() } else { None };
    if let Some(s)=size { setup.push((format!("{base}/size"),s.encode())); }
    publish_retry(&c,&setup)?;
    let mut resize_seq=0;
    let ci=c.clone(); let bi=base.clone();
    // stdin can remain blocked after the remote process exits; process exit ends this thread.
    thread::spawn(move || { if let Err(e)=send_stream(&ci,&bi,"stdin",io::stdin()) { eprintln!("stdin: {e}"); } });
    let co=c.clone(); let bo=base.clone();
    let out=thread::spawn(move || receive_stream(&co,&bo,"stdout",io::stdout().lock()));
    let ce=c.clone(); let be=base.clone();
    let err=thread::spawn(move || receive_stream(&ce,&be,"stderr",io::stderr().lock()));
    let start=Instant::now();
    let mut heartbeat=Heartbeat::new();
    let mut peer=PeerHeartbeat::new();
    let mut last_sync=Instant::now();
    let status=loop {
        if let Err(e)=refresh(&c) {
            eprintln!("queue refresh: {e}");
            if last_sync.elapsed()>=HEARTBEAT_TIMEOUT || start.elapsed()>c.timeout { return Err("queue unavailable".into()); }
            thread::sleep(c.poll);
            continue;
        }
        last_sync=Instant::now();
        if read(&c,&format!("{base}/orphaned"))?.is_some() {
            out.join().map_err(|_| "stdout thread panicked")??;
            err.join().map_err(|_| "stderr thread panicked")??;
            return Err("orphaned session: remote command outcome unknown".into());
        }
        if let Some(data)=read(&c,&format!("{base}/exit"))? { break String::from_utf8(data)?.parse::<i32>()?; }
        if let Err(e)=heartbeat.tick(&c,&base,"client-heartbeat") { eprintln!("heartbeat: {e}"); }
        if read(&c,&format!("{base}/claimed"))?.is_some() && !peer.observe(&c,&base,"server-heartbeat")? {
            let _=publish(&c,&format!("{base}/cancel"),b"server heartbeat expired");
            return Err("server heartbeat expired".into());
        }
        if tty && let Ok(next)=pty::Size::read(0) && size!=Some(next) {
            publish_retry(&c,&[(packet(&base,"resize",resize_seq),next.encode())])?;
            resize_seq+=1;
            size=Some(next);
        }
        if start.elapsed()>c.timeout {
            let _=publish(&c,&format!("{base}/cancel"),b"timeout");
            return Err("session timeout".into());
        }
        thread::sleep(c.poll);
    };
    out.join().map_err(|_| "stdout thread panicked")??;
    err.join().map_err(|_| "stderr thread panicked")??;
    if let Err(e)=acknowledge(&c,&base) { eprintln!("session acknowledgement: {e}"); }
    Ok(status.clamp(0,255))
}
fn main() {
    match run() { Ok(code)=>std::process::exit(code), Err(e)=>{eprintln!("gitssh: {e}");std::process::exit(255)} }
}
