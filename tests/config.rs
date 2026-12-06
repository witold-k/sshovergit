use super::*;

fn defaults() -> Config {
    Config { repo: ".".into(), branch: "main".into(), poll: Duration::from_secs(2), timeout: Duration::from_secs(300) }
}

#[test]
fn option_overrides() {
    let (c,target)=parse_options(defaults(), ["--repo","queue","--branch","transport","--poll","0","--timeout","42","--target","user@host"].into_iter().map(String::from)).unwrap();
    assert_eq!(c.repo, PathBuf::from("queue"));
    assert_eq!(c.branch,"transport");
    assert_eq!(c.poll,Duration::from_secs(1));
    assert_eq!(c.timeout,Duration::from_secs(42));
    assert_eq!(target.as_deref(),Some("user@host"));
}

#[test]
fn invalid_options() {
    for args in [vec!["--repo"],vec!["--unknown","x"],vec!["--poll","bad"],vec!["--timeout","-1"]] {
        assert!(parse_options(defaults(),args.into_iter().map(String::from)).is_err());
    }
}
