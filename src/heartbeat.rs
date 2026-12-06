use crate::{Config, Result, packet, publish, read};
use std::time::Duration;

pub const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(10);
pub const HEARTBEAT_TIMEOUT: Duration = Duration::from_secs(60);

// Immutable sequence markers avoid conflicts between independent clones.
pub struct Heartbeat { next:u64, last:std::time::Instant }
impl Heartbeat {
    pub fn new()->Self { Self{next:0,last:std::time::Instant::now()} }
    pub fn tick(&mut self,c:&Config,base:&str,role:&str)->Result<()> {
        if self.last.elapsed()>=HEARTBEAT_INTERVAL {
            publish(c,&packet(base,role,self.next),b"1")?;
            self.next+=1;
            self.last=std::time::Instant::now();
        }
        Ok(())
    }
}
impl Default for Heartbeat { fn default()->Self { Self::new() } }
pub struct PeerHeartbeat { next:u64, last:std::time::Instant }
impl PeerHeartbeat {
    pub fn new()->Self { Self{next:0,last:std::time::Instant::now()} }
    pub fn observe(&mut self,c:&Config,base:&str,role:&str)->Result<bool> {
        while read(c,&packet(base,role,self.next))?.is_some() {
            self.next+=1;
            self.last=std::time::Instant::now();
        }
        Ok(self.last.elapsed()<HEARTBEAT_TIMEOUT)
    }
}
impl Default for PeerHeartbeat { fn default()->Self { Self::new() } }


#[cfg(test)]
#[path = "../tests/heartbeat.rs"]
mod tests;
