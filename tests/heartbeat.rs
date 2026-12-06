use super::*;
#[test]
fn heartbeat_defaults() {
    let sender=Heartbeat::default();
    let receiver=PeerHeartbeat::default();
    assert_eq!(sender.next,0);
    assert_eq!(receiver.next,0);
    assert!(sender.last.elapsed()<HEARTBEAT_INTERVAL);
    assert!(receiver.last.elapsed()<HEARTBEAT_TIMEOUT);
}
