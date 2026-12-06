use super::*;
#[test] fn size_roundtrip() {
    let s=Size{rows:24,cols:80};
    assert_eq!(Size::decode(&s.encode()).unwrap(),s);
    assert!(Size::decode(b"bad").is_err());
}

#[test]
fn pty_descriptors_and_size() {
    let size = Size { rows: 35, cols: 120 };
    let (master, slave) = open(size).unwrap();
    for fd in [master.as_raw_fd(), slave.as_raw_fd()] {
        let flags = unsafe { libc::fcntl(fd, libc::F_GETFD) };
        assert!(flags >= 0 && flags & libc::FD_CLOEXEC != 0);
        assert_eq!(Size::read(fd).unwrap(), size);
    }
}
