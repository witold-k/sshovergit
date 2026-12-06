use crate::Result;
use std::{fs::File,io,os::fd::{AsRawFd,FromRawFd,RawFd}};

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct Size { pub rows:u16, pub cols:u16 }
impl Size {
    pub fn read(fd:RawFd)->Result<Self> {
        let mut ws=libc::winsize{ws_row:0,ws_col:0,ws_xpixel:0,ws_ypixel:0};
        if unsafe { libc::ioctl(fd,libc::TIOCGWINSZ,&mut ws) }<0 { return Err(io::Error::last_os_error().into()); }
        Ok(Self{rows:ws.ws_row,cols:ws.ws_col})
    }
    pub fn apply(self,fd:RawFd)->Result<()> {
        let ws=libc::winsize{ws_row:self.rows,ws_col:self.cols,ws_xpixel:0,ws_ypixel:0};
        if unsafe { libc::ioctl(fd,libc::TIOCSWINSZ,&ws) }<0 { return Err(io::Error::last_os_error().into()); }
        Ok(())
    }
    pub fn encode(self)->Vec<u8> { format!("{} {}",self.rows,self.cols).into_bytes() }
    pub fn decode(data:&[u8])->Result<Self> {
        let s=std::str::from_utf8(data)?;
        let (r,c)=s.split_once(' ').ok_or("invalid terminal size")?;
        Ok(Self{rows:r.parse()?,cols:c.parse()?})
    }
}
pub fn open(size:Size)->Result<(File,File)> {
    // Allocate both descriptors with CLOEXEC atomically, before another worker can spawn.
    let fd=unsafe { libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY | libc::O_CLOEXEC) };
    if fd<0 { return Err(io::Error::last_os_error().into()); }
    let master=unsafe { File::from_raw_fd(fd) };
    if unsafe { libc::grantpt(fd) }<0 || unsafe { libc::unlockpt(fd) }<0 {
        return Err(io::Error::last_os_error().into());
    }
    // Linux TIOCGPTPEER opens the corresponding slave without a pathname race.
    let fd=unsafe { libc::ioctl(master.as_raw_fd(),libc::TIOCGPTPEER,libc::O_RDWR | libc::O_NOCTTY | libc::O_CLOEXEC) };
    if fd<0 { return Err(io::Error::last_os_error().into()); }
    let slave=unsafe { File::from_raw_fd(fd) };
    size.apply(slave.as_raw_fd())?;
    Ok((master,slave))
}
pub struct PtyReader(pub File);
impl io::Read for PtyReader {
    fn read(&mut self,buf:&mut [u8])->io::Result<usize> {
        match io::Read::read(&mut self.0,buf) {
            Err(e) if e.raw_os_error()==Some(libc::EIO)=>Ok(0),
            result=>result,
        }
    }
}

#[cfg(test)]
#[path = "../tests/pty.rs"]
mod tests;
