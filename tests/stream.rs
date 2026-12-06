use super::*;
use crate::random_id;
use std::path::PathBuf;
#[test] fn packet_order() { assert!(packet("s","stdin",9)<packet("s","stdin",10)); }
#[test]
fn stream_terminal_markers() {
    let root=std::env::temp_dir().join(format!("gitssh-test-{}",random_id().unwrap()));
    struct Cleanup(PathBuf);
    impl Drop for Cleanup { fn drop(&mut self) { let _=fs::remove_dir_all(&self.0); } }
    let _cleanup=Cleanup(root.clone());
    fs::create_dir_all(root.join(".git")).unwrap();
    let c=Config{repo:root.clone(),branch:"main".into(),poll:Duration::from_secs(1),timeout:Duration::from_secs(60)};
    let base="sessions/test";
    fs::create_dir_all(root.join(base).join("stdout")).unwrap();
    assert!(matches!(stream_state(&c,base,"stdout",0).unwrap(),StreamState::Pending));
    fs::write(root.join(packet(base,"stdout",0)),b"hello").unwrap();
    fs::write(root.join(base).join("exit"),b"0").unwrap();
    assert!(matches!(stream_state(&c,base,"stdout",0).unwrap(),StreamState::Data(data) if data==b"hello"));
    assert!(matches!(stream_state(&c,base,"stdout",1).unwrap(),StreamState::MissingEof));
    assert!(matches!(stream_state(&c,base,"stdin",0).unwrap(),StreamState::End));
    fs::write(root.join(base).join("orphaned"),b"unknown").unwrap();
    let mut output=Vec::new();
    receive_stream(&c,base,"stdout",&mut output).unwrap();
    assert_eq!(output,b"hello");
}

