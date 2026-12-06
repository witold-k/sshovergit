use super::*;
use crate::{random_id, packet, publish, publish_batch, refresh, sessions};
use std::path::PathBuf;

#[test]
fn retention_requires_acknowledged_exit() {
    let root=std::env::temp_dir().join(format!("gitssh-test-{}",random_id().unwrap()));
    struct Cleanup(PathBuf);
    impl Drop for Cleanup { fn drop(&mut self) { let _=fs::remove_dir_all(&self.0); } }
    let _cleanup=Cleanup(root.clone());
    fs::create_dir_all(root.join(".git")).unwrap();
    let c=Config{repo:root.clone(),branch:"main".into(),poll:Duration::from_secs(1),timeout:Duration::from_secs(60)};
    git(&c,&["init","-b","main"]).unwrap();
    git(&c,&["-c","user.name=test","-c","user.email=test@localhost","commit","--allow-empty","-m","initial"]).unwrap();
    let id="a".repeat(32);
    let p=root.join("sessions").join(&id);
    fs::create_dir_all(&p).unwrap();
    fs::write(p.join("claimed"),b"1").unwrap();
    fs::write(p.join("exit"),b"0").unwrap();
    assert!(retention_candidates(&c,Duration::ZERO).unwrap().is_empty());
    fs::write(p.join("ack"),b"0").unwrap();
    assert_eq!(retention_candidates(&c,Duration::from_secs(60)).unwrap(),vec![id]);
    fs::write(p.join("retired"),b"1").unwrap();
    assert!(retention_candidates(&c,Duration::ZERO).unwrap().is_empty());
}

#[test]
fn retirement_preserves_terminal_markers() {
    let root=std::env::temp_dir().join(format!("gitssh-test-{}",random_id().unwrap()));
    struct Cleanup(PathBuf);
    impl Drop for Cleanup { fn drop(&mut self) { let _=fs::remove_dir_all(&self.0); } }
    let _cleanup=Cleanup(root.clone());
    fs::create_dir_all(root.join("queue")).unwrap();
    let c=Config{repo:root.join("queue"),branch:"main".into(),poll:Duration::from_secs(1),timeout:Duration::from_secs(60)};
    git(&c,&["init","-b","main"]).unwrap();
    git(&c,&["init","--bare",root.join("remote.git").to_str().unwrap()]).unwrap();
    git(&c,&["remote","add","origin",root.join("remote.git").to_str().unwrap()]).unwrap();
    let id="a".repeat(32);
    let base=format!("sessions/{id}");
    let packets:Vec<_>=[("connect","cat"),("claimed","1"),("exit","0"),("ack","0"),("stdout/0000000000000000.bin","hello")].iter().map(|(name,data)|(format!("{base}/{name}"),data.as_bytes().to_vec())).collect();
    publish_batch(&c,&packets).unwrap();
    retire_session(&c,&id).unwrap();
    for marker in ["claimed","exit","ack","retired"] { assert!(c.repo.join(&base).join(marker).is_file()); }
    assert!(!c.repo.join(&base).join("connect").exists());
    assert!(!c.repo.join(&base).join("stdout").exists());
    assert!(sessions(&c).unwrap().is_empty());
    assert!(retention_candidates(&c,Duration::ZERO).unwrap().is_empty());
    assert!(publish(&c,&format!("{base}/connect"),b"cat").is_err());
    retire_session(&c,&id).unwrap();
    assert!(git(&c,&["status","--porcelain"]).unwrap().stdout.is_empty());
}

#[test]
fn refresh_recovers_interrupted_retirement() {
    let root=std::env::temp_dir().join(format!("gitssh-test-{}",random_id().unwrap()));
    struct Cleanup(PathBuf);
    impl Drop for Cleanup { fn drop(&mut self) { let _=fs::remove_dir_all(&self.0); } }
    let _cleanup=Cleanup(root.clone());
    fs::create_dir_all(root.join("queue")).unwrap();
    let c=Config{repo:root.join("queue"),branch:"main".into(),poll:Duration::from_secs(1),timeout:Duration::from_secs(60)};
    git(&c,&["init","-b","main"]).unwrap();
    git(&c,&["init","--bare",root.join("remote.git").to_str().unwrap()]).unwrap();
    git(&c,&["remote","add","origin",root.join("remote.git").to_str().unwrap()]).unwrap();
    let id="a".repeat(32);
    let base=format!("sessions/{id}");
    let packets:Vec<_>=[("connect","cat"),("claimed","1"),("exit","0"),("ack","0"),("stdout/0000000000000000.bin","hello")].iter().map(|(name,data)|(format!("{base}/{name}"),data.as_bytes().to_vec())).collect();
    publish_batch(&c,&packets).unwrap();
    publish(&c,&format!("{base}/retired"),b"1").unwrap();
    git(&c,&["rm","-r","--",&format!("{base}/connect"),&format!("{base}/stdout")]).unwrap();
    refresh(&c).unwrap();
    for marker in ["claimed","exit","ack","retired"] { assert!(c.repo.join(&base).join(marker).is_file()); }
    assert!(!c.repo.join(&base).join("connect").exists());
    assert!(!c.repo.join(&base).join("stdout").exists());
    assert!(sessions(&c).unwrap().is_empty());
    assert!(retention_candidates(&c,Duration::ZERO).unwrap().is_empty());
    assert!(publish(&c,&format!("{base}/connect"),b"cat").is_err());
    retire_session(&c,&id).unwrap();
    assert!(git(&c,&["status","--porcelain"]).unwrap().stdout.is_empty());
}

#[test]
fn stale_clone_reconciles_retired_payload() {
    let root=std::env::temp_dir().join(format!("gitssh-test-{}",random_id().unwrap()));
    struct Cleanup(PathBuf);
    impl Drop for Cleanup { fn drop(&mut self) { let _=fs::remove_dir_all(&self.0); } }
    let _cleanup=Cleanup(root.clone());
    fs::create_dir_all(root.join("queue")).unwrap();
    let c=Config{repo:root.join("queue"),branch:"main".into(),poll:Duration::from_secs(1),timeout:Duration::from_secs(60)};
    git(&c,&["init","-b","main"]).unwrap();
    git(&c,&["init","--bare",root.join("remote.git").to_str().unwrap()]).unwrap();
    git(&c,&["remote","add","origin",root.join("remote.git").to_str().unwrap()]).unwrap();
    let id="a".repeat(32);
    let base=format!("sessions/{id}");
    let packets:Vec<_>=[("connect","cat"),("claimed","1"),("exit","0"),("ack","0")].iter().map(|(name,data)|(format!("{base}/{name}"),data.as_bytes().to_vec())).collect();
    publish_batch(&c,&packets).unwrap();
    let stale=Config{repo:root.join("stale"),..c.clone()};
    git(&c,&["clone","-b","main",root.join("remote.git").to_str().unwrap(),stale.repo.to_str().unwrap()]).unwrap();
    git(&stale,&["config","user.name","test"]).unwrap();
    git(&stale,&["config","user.email","test@localhost"]).unwrap();
    retire_session(&c,&id).unwrap();
    let late=packet(&base,"stdin",0);
    publish(&stale,&late,b"late").unwrap();
    refresh(&c).unwrap();
    for clone in [&c,&stale] {
        assert!(!clone.repo.join(&late).exists());
        assert!(clone.repo.join(&base).join("retired").is_file());
        assert!(sessions(clone).unwrap().is_empty());
        assert!(git(clone,&["status","--porcelain"]).unwrap().stdout.is_empty());
    }
    assert!(git(&c,&["ls-tree","-r","--name-only","origin/main","--",&late]).unwrap().stdout.is_empty());
    assert!(publish(&stale,&late,b"late").is_err());
}
