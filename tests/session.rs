use super::*;
use std::{path::PathBuf, time::Duration};

#[test] fn id_format() { assert_eq!(random_id().unwrap().len(),32); }

#[test]
fn session_classification() {
    let root=std::env::temp_dir().join(format!("gitssh-test-{}",random_id().unwrap()));
    struct Cleanup(PathBuf);
    impl Drop for Cleanup { fn drop(&mut self) { let _=fs::remove_dir_all(&self.0); } }
    let _cleanup=Cleanup(root.clone());
    fs::create_dir_all(root.join(".git")).unwrap();
    let c=Config{repo:root.clone(),branch:"main".into(),poll:Duration::from_secs(1),timeout:Duration::from_secs(60)};
    let cases=[("a",vec!["connect"]),("b",vec!["connect","claimed"]),("c",vec!["connect","claimed","exit"]),("d",vec!["connect","claimed","orphaned"])];
    for (prefix,markers) in cases {
        let dir=root.join("sessions").join(prefix.repeat(32));
        fs::create_dir_all(&dir).unwrap();
        for marker in markers { fs::write(dir.join(marker),b"1").unwrap(); }
    }
    assert_eq!(sessions(&c).unwrap(),vec!["a".repeat(32)]);
    assert_eq!(orphaned_sessions(&c).unwrap(),vec!["b".repeat(32)]);
}
#[test]
fn terminal_type_validation() {
    assert!(valid_term("xterm-256color"));
    assert!(!valid_term(""));
    assert!(!valid_term("bad term"));
    assert!(!valid_term(&"x".repeat(129)));
}

