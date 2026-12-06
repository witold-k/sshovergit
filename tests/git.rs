use super::*;
use crate::random_id;
use std::path::PathBuf;

#[test]
fn interrupted_rebase_recovery() {
    let root=std::env::temp_dir().join(format!("gitssh-test-{}",random_id().unwrap()));
    struct Cleanup(PathBuf);
    impl Drop for Cleanup { fn drop(&mut self) { let _=fs::remove_dir_all(&self.0); } }
    let _cleanup=Cleanup(root.clone());
    fs::create_dir_all(&root).unwrap();
    let c=Config{repo:root.clone(),branch:"main".into(),poll:Duration::from_secs(1),timeout:Duration::from_secs(60)};
    git(&c,&["init","-b","main"]).unwrap();
    git(&c,&["-c","user.name=test","-c","user.email=test@localhost","commit","--allow-empty","-m","initial"]).unwrap();
    recover_rebase(&c).unwrap();
    fs::write(root.join(".git/index.lock"),b"lock").unwrap();
    assert!(recover_rebase(&c).is_err());
    assert!(root.join(".git/index.lock").exists());
    fs::remove_file(root.join(".git/index.lock")).unwrap();
    git(&c,&["checkout","-b","other"]).unwrap();
    assert!(recover_rebase(&c).is_err());
    git(&c,&["checkout","main"]).unwrap();
    recover_rebase(&c).unwrap();
}

#[test]
fn recover_conflicting_rebase() {
    let root=std::env::temp_dir().join(format!("gitssh-test-{}",random_id().unwrap()));
    struct Cleanup(PathBuf);
    impl Drop for Cleanup { fn drop(&mut self) { let _=fs::remove_dir_all(&self.0); } }
    let _cleanup=Cleanup(root.clone());
    fs::create_dir_all(&root).unwrap();
    let c=Config{repo:root.clone(),branch:"main".into(),poll:Duration::from_secs(1),timeout:Duration::from_secs(60)};
    git(&c,&["init","-b","main"]).unwrap();
    git(&c,&["config","user.name","test"]).unwrap();
    git(&c,&["config","user.email","test@localhost"]).unwrap();
    fs::write(root.join("packet"),b"base").unwrap();
    commit_files(&c,&["packet"],"base").unwrap();
    git(&c,&["checkout","-b","other"]).unwrap();
    fs::write(root.join("packet"),b"other").unwrap();
    commit_files(&c,&["packet"],"other").unwrap();
    git(&c,&["checkout","main"]).unwrap();
    fs::write(root.join("packet"),b"main").unwrap();
    commit_files(&c,&["packet"],"main").unwrap();
    let before=git(&c,&["rev-parse","HEAD"]).unwrap().stdout;
    assert!(git(&c,&["rebase","other"]).is_err());
    recover_rebase(&c).unwrap();
    assert_eq!(git(&c,&["rev-parse","HEAD"]).unwrap().stdout,before);
    assert_eq!(fs::read(root.join("packet")).unwrap(),b"main");
    assert!(git(&c,&["status","--porcelain"]).unwrap().stdout.is_empty());
}

#[test]
fn nested_recovery_budget() {
    let outer=Budget::new(Instant::now()+Duration::from_secs(2));
    assert!(remaining(Duration::from_secs(10))<=Duration::from_secs(2));
    {
        let _inner=Budget::new(Instant::now());
        assert!(remaining(Duration::from_secs(10)).is_zero());
        let c=Config{repo:PathBuf::from("."),branch:"main".into(),poll:Duration::from_secs(1),timeout:Duration::from_secs(60)};
        assert!(git_command(&c).is_err());
    }
    assert!(!remaining(Duration::from_secs(10)).is_zero());
    drop(outer);
    assert_eq!(remaining(Duration::from_secs(10)),Duration::from_secs(10));
}


#[test]
fn batch_retry_and_duplicate_rejection() {
    let root=std::env::temp_dir().join(format!("gitssh-test-{}",random_id().unwrap()));
    struct Cleanup(PathBuf);
    impl Drop for Cleanup { fn drop(&mut self) { let _=fs::remove_dir_all(&self.0); } }
    let _cleanup=Cleanup(root.clone());
    fs::create_dir_all(root.join("queue")).unwrap();
    let c=Config{repo:root.join("queue"),branch:"main".into(),poll:Duration::from_secs(1),timeout:Duration::from_secs(60)};
    git(&c,&["init","-b","main"]).unwrap();
    git(&c,&["init","--bare","../remote.git"]).unwrap();
    git(&c,&["remote","add","origin","../remote.git"]).unwrap();
    git(&c,&["-c","user.name=test","-c","user.email=test@localhost","commit","--allow-empty","-m","initial"]).unwrap();
    git(&c,&["push","origin","main"]).unwrap();
    let a=format!("sessions/{}/connect",random_id().unwrap());
    let b=format!("{}/tty",a.rsplit_once('/').unwrap().0);
    assert!(publish_batch(&c,&[(a.clone(),b"a".to_vec()),(a.clone(),b"b".to_vec())]).is_err());
    assert!(!c.repo.join(&a).exists());
    // Simulate interruption after writing one file, before committing the batch.
    write_atomic(&c.repo.join(&a),b"command").unwrap();
    let batch=[(a.clone(),b"command".to_vec()),(b.clone(),b"1".to_vec())];
    publish_batch(&c,&batch).unwrap();
    let head=git(&c,&["rev-parse","HEAD"]).unwrap().stdout;
    publish_batch(&c,&batch).unwrap();
    assert_eq!(git(&c,&["rev-parse","HEAD"]).unwrap().stdout,head);
    assert_eq!(git(&c,&["show",&format!("HEAD:{a}")]).unwrap().stdout,b"command");
    assert_eq!(git(&c,&["show",&format!("HEAD:{b}")]).unwrap().stdout,b"1");
    assert!(git(&c,&["status","--porcelain"]).unwrap().stdout.is_empty());
}
