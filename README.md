# sshovergit

Experimental bidirectional SSH shell and exec bridge over Git. OpenSSH sshd exposes the virtual endpoint; gitssh forwards stdin and receives stdout, stderr and exit status. gitsshserver opens the actual SSH connection and streams data in both directions while it runs.

## Setup

Build with `cargo build --release --bins` or install both executables with `just install`. Requires Linux 4.13 or newer (TIOCGPTPEER), Git, OpenSSH, GNU coreutils (timeout and stty), and Rust 1.89 or newer. Use separate clones of a dedicated private queue repository, with the same initialized branch (default main) checked out and origin configured. Both clones need push/pull credentials.

On the client-facing sshd account, configure a restricted authorized_keys entry (replace the sample key):

```
restrict,pty,command="/usr/local/bin/gitssh --repo /srv/gitssh/client --timeout 360" ssh-ed25519 AAAA... client-key
```

On the server side:

```sh
gitsshserver --repo /srv/gitssh/server --target user@real-host --timeout 300
```

Configure SSH keys and known_hosts on the server beforehand. Host key checking is strict. Test from a normal SSH client:

```sh
printf 'hello\n' | ssh bridge@virtual-host cat
ssh bridge@virtual-host 'printf first; sleep 10; printf second'
```

## Protocol

Each session has a random 128-bit identifier. Under sessions/ID, connect contains the command, claimed marks the server's durable execution claim, stdin/stdout/stderr each contain ordered 32 KiB maximum binary chunks named with zero-padded sequence numbers, an empty chunk terminates its stream, and exit contains the numeric status. Each stream batches up to 32 packets (1 MiB) with a 40 ms collection window into one commit and push; one polling loop per endpoint refreshes the clone, and stream readers consume local packets in sequence. Independent threads handle each direction. Git operations are serialized within each clone.

## Limitations and security

Interactive login shells and remote PTY allocation are supported experimentally. Enable PTY on the restricted sshd account (restrict,pty in authorized_keys; do not enable forwarding). Connect with ssh -tt bridge@virtual-host. Client uses stty raw -echo and restores settings on normal return. Requires stty. Validated TERM metadata is propagated to the inner SSH process. Initial terminal size and subsequent resize events are forwarded through a Linux PTY. Explicit signal forwarding, SSH forwarding and SFTP are not implemented. Remote PTY merges stdout and stderr. Session duration timeouts still apply; choose longer timeouts for interactive use. One active server per queue; server handles up to 16 concurrent sessions. Polling and batched commits still incur substantial latency and history growth. Client timeout publishes a cancellation marker; the server terminates its local SSH subprocess when it observes it. The local SSH subprocess is also killed and reaped on session error paths. This does not guarantee termination of remote descendants. No reconnect or replay of claimed sessions. Abandoned claims are marked orphaned; the remote outcome remains unknown. Heartbeats are published every 10 seconds, with a 60-second peer timeout. Timeout is a session duration limit; use a longer client timeout than server timeout. Git subprocesses are bounded to 10 seconds; publication retries share a deadline of at most 60 seconds. Filesystem operations and session shutdown are not hard real-time bounded. Local locks use OS file locking and release on process termination. Requires Rust 1.89 or newer. No end-to-end encryption of queue contents. Anyone with queue write access can request remote execution as the configured target user. Restrict queue access and remote privileges; commands and output remain in Git history. Do not send secrets. Use dedicated trusted clones and never use the source repository as the queue.

## Retention and recovery

Set GITSSH_RETENTION_SECONDS on gitsshserver to enable cleanup of acknowledged completed sessions after the specified age. Unset means disabled. Claim, exit, acknowledgement and retirement markers remain. Payload deletion uses normal commits, not history rewriting; historical commands and output remain accessible.

Git recovery retries identical packet batches (including identical files left uncommitted by a failed attempt), rejects duplicate batch paths before writing, disables rebase autostash, aborts interrupted rebases, and refuses to remove index.lock automatically. Interrupted staged retirement deletions are recovered, and late payloads from stale clones are reconciled after synchronization. This is not a remote-side write prohibition. Run only one server per queue; the exclusive server lock protects one clone, not multiple clones.

See [protocol and operational constraints](docs/PROTOCOL.md) for the session lifecycle and recovery guarantees.

## Architecture

- src/bin/gitssh.rs: virtual SSH endpoint and client session orchestration.
- src/bin/gitsshserver.rs: real SSH subprocesses and server session orchestration.
- src/git.rs: Git transport, repository locking, deadlines and recovery.
- src/heartbeat.rs: peer liveness.
- src/pty.rs: Linux terminal allocation and resizing.
- src/stream.rs: ordered binary packets, batching, EOF and stream termination.
- src/lib.rs: shared API and reexports.
- src/config.rs: command-line configuration and queue validation.
- src/retention.rs: acknowledged session retirement, payload cleanup and interrupted deletion recovery.
- src/session.rs: session identity, classification and terminal metadata validation.

Unit tests mirror these source modules under tests/. The verified baseline at 093d652 is 18 passing tests, successful release builds and no binary Clippy warnings. Full SSH end-to-end validation remains pending.

## Verification

For the regular development workflow run `just rbuild`. The automated SSH acceptance test is separate and remains unverified.

Run cargo test --all-targets and cargo clippy --all-targets. Test binary stdin/stdout, stderr, exit status, incremental output and interruption using two clones and a real SSH target. Compilation and integration testing are required before deployment.

## Real end-to-end test

Run `just e2e` from a non-root Linux account with sudo access, Python 3, Git, OpenSSH client/server and runuser installed. The harness builds the binaries, creates a temporary bare Git repository and two clones, generates ephemeral SSH keys, launches two loopback-only sshd instances and the bridge worker, tests binary roundtrip, stderr/exit status and interactive PTY shell, and cleans up. It does not modify system sshd configuration or use an external Git repository. The system sshd runtime directory must already exist (on Ubuntu, /run/sshd). The test requires a usable local login account and shell. It has not yet been executed by the author.

See [the detailed E2E testing guide](docs/E2E.md) for Ubuntu prerequisites, sudo authentication, exact commands, expected output, troubleshooting and optional manual interactive acceptance testing.

## Test layout

Unit test files mirror production paths under `tests/` (for example, `src/pty.rs` maps to `tests/pty.rs`). Source modules include their tests with `#[cfg(test)]` and `#[path]`, preserving private access. Cargo automatic integration-test discovery is disabled to avoid compiling these files twice. Run unit tests with `cargo test` or `just rbuild`. The separate Python end-to-end harness remains available through `just e2e`. Future binary unit tests belong in `tests/bin/`.
