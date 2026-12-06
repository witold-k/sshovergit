# sshovergit

**SSH when Git is the only remaining shared communication channel.**

sshovergit is an experimental bidirectional SSH shell and command-execution bridge over ordinary Git repositories.

It was created for situations where two machines cannot communicate directly, but both can access the same Git repository. The operator may control only that repository, not the Git hosting infrastructure.

## The idea

An ordinary writable Git repository becomes a persistent communication medium. Commands, input, output and session state travel through Git commits rather than a direct network connection.

No custom software, webhook, API, CI runner or relay needs to be installed on the Git hosting service. GitHub, GitLab and other standard Git hosts are potential transports, subject to their access policies and limits.

The bridge is intended for authorized environments. Its goal is connectivity when conventional remote access is unavailable, not competitive SSH latency.

## Architecture

```mermaid
flowchart TB
    subgraph A["Client side"]
        direction LR
        U["SSH client"] <-->|SSH| D["OpenSSH sshd"]
        D <-->|Streams| C["gitssh"]
    end

    G[("Shared Git repository")]

    subgraph B["Server side"]
        direction LR
        S["gitsshserver"] <-->|SSH| T["Target host"]
    end

    A <-->|Client clone: push / fetch| G
    G <-->|Server clone: push / fetch| B
```

The two bridge endpoints run on machines controlled by the operator. They independently synchronize their local clones with the shared repository. No direct connection between the bridge endpoints is required.

- **gitssh** is invoked by OpenSSH as a forced command. It publishes session requests and input, and returns output and exit status to the SSH client.
- **Git repository** stores ordered binary packets and session metadata. The hosting service performs only ordinary Git operations.
- **gitsshserver** polls the repository, claims sessions and opens an SSH connection to the configured target.

The bridge terminates and recreates SSH connections; it does not tunnel the original encrypted SSH protocol transparently.

## Session lifecycle

```mermaid
sequenceDiagram
    participant C as gitssh
    participant G as Git repository
    participant S as gitsshserver
    participant T as SSH target
    C->>G: Publish session request
    S->>G: Fetch request
    S->>G: Publish durable claim
    S->>T: Open SSH session
    loop While session is active
        C->>G: Publish stdin packets
        G-->>S: Fetch stdin
        S->>T: Forward input
        T-->>S: Output
        S->>G: Publish output packets
        G-->>C: Fetch output
    end
    T-->>S: Exit status
    S->>G: Publish EOF and exit status
    G-->>C: Fetch final result
    C->>G: Acknowledge completion
```

Each session has a random 128-bit identifier. Streams use ordered binary chunks of up to 32 KiB; an empty chunk marks EOF. Up to 32 packets (1 MiB) are batched with a 40 ms collection window.

Independent threads handle streams in both directions. Each endpoint refreshes its clone through a polling loop, with Git operations serialized within the clone.

Heartbeats, cancellation and durable claims support failure detection. Claimed sessions are never automatically replayed after an ambiguous interruption.

See [protocol and operational constraints](docs/PROTOCOL.md) for the detailed guarantees.

## Source layout

| Component | Responsibility |
| --- | --- |
| [gitssh](src/bin/gitssh.rs) | Client endpoint and session orchestration |
| [gitsshserver](src/bin/gitsshserver.rs) | Target SSH connections and server orchestration |
| [git](src/git.rs) | Repository synchronization, locking and recovery |
| [stream](src/stream.rs) | Binary packets, batching and EOF |
| [session](src/session.rs) | Session identity, lifecycle and metadata |
| [heartbeat](src/heartbeat.rs) | Peer liveness |
| [pty](src/pty.rs) | Linux terminal allocation and resizing |
| [retention](src/retention.rs) | Acknowledged session cleanup |
| [config](src/config.rs) | Configuration and queue validation |
| [lib](src/lib.rs) | Shared public API |

## Setup

Requires Linux 4.13 or newer (TIOCGPTPEER), Rust 1.89 or newer, Git, OpenSSH and GNU coreutils (timeout and stty).

Build with `cargo build --release --bins` or install both executables with `just install`.

Use two separate clones of a dedicated private queue repository. Both clones need push/fetch credentials, an origin remote and the same initialized branch (default main).

On the client-facing sshd account, configure a restricted authorized_keys entry (replace the sample key):

```text
restrict,pty,command="/usr/local/bin/gitssh --repo /srv/gitssh/client --timeout 360" ssh-ed25519 AAAA... client-key
```

On the server side:

```sh
gitsshserver --repo /srv/gitssh/server --target user@real-host --timeout 300
```

Configure SSH keys and known_hosts on the server beforehand. Host key checking is strict.

Test with a normal SSH client:

```sh
printf 'hello\n' | ssh bridge@virtual-host cat
ssh bridge@virtual-host 'printf first; sleep 10; printf second'
ssh -tt bridge@virtual-host
```

## Capabilities and limitations

| Capability | Status |
| --- | --- |
| Remote command execution | Implemented |
| Bidirectional binary streams and exit status | Implemented |
| Interactive shell, TERM and terminal resizing | Experimental |
| Concurrent sessions | Up to 16 per server |
| Reconnect and automatic replay | Not supported |
| Explicit signal forwarding, SSH forwarding and SFTP | Not supported |
| End-to-end encryption of queue contents | Not implemented |

Git polling and commits introduce latency and history growth. Remote PTYs merge stdout and stderr. The client uses raw terminal mode and restores settings on normal return.

Heartbeats are published every 10 seconds, with a 60-second peer timeout. Session timeouts limit total duration; configure the client timeout longer than the server timeout.

Cancellation and session errors terminate the local SSH subprocess, but cannot guarantee termination of remote descendants. Abandoned claims are marked orphaned, with an unknown remote outcome.

Git subprocesses have a 10-second timeout; publication retries share a deadline of at most 60 seconds. Filesystem operations and session shutdown are not hard real-time bounded.

## Security and trust

The current implementation requires a trusted private queue. Anyone with queue write access can request execution as the configured target user.

Commands and output remain in Git history and are not end-to-end encrypted. Do not send secrets. Restrict repository access and target privileges, disable SSH forwarding and never use the source repository as the queue.

Endpoint encryption and authentication independent of the Git provider are desirable future improvements, not current guarantees. The provider can always interrupt or deny transport.

## Retention and recovery

Set `GITSSH_RETENTION_SECONDS` on gitsshserver to enable cleanup of acknowledged completed sessions after the specified age. Unset means disabled.

Claim, exit, acknowledgement and retirement markers remain. Normal deletion commits do not erase historical payloads.

Git recovery retries identical packet batches, including identical files left uncommitted by failed attempts. It rejects duplicate batch paths, disables rebase autostash, aborts interrupted rebases and does not automatically remove index.lock.

Interrupted retirement deletions are recovered and late payloads from stale clones are reconciled after synchronization. This does not prohibit remote writes.

Run only one active server per queue. The exclusive server lock protects a single clone, not multiple clones.

## Development and verification

Run `just rbuild` for the regular development workflow, or use:

```sh
cargo test --all-targets
cargo clippy --all-targets
```

Unit tests mirror source paths under tests/ and are included using cfg(test) and path attributes. Automatic Cargo integration-test discovery is disabled to avoid compiling them twice. Future binary unit tests belong in tests/bin/.

The documented baseline at 093d652 is 18 passing tests, successful release builds and no binary Clippy warnings. Full SSH end-to-end validation remains pending.

### End-to-end test

```sh
sudo -v
just e2e
```

Run from a non-root Linux account with sudo access, Python 3, Git, OpenSSH client/server and runuser installed. The system sshd runtime directory must exist (on Ubuntu, /run/sshd).

The harness creates a temporary bare repository, two clones, ephemeral SSH keys and two loopback-only SSH daemons. It checks binary roundtrip, stderr, exit status and an interactive PTY shell, then cleans up. No external Git repository or changes to system sshd configuration are required.

See the [E2E testing guide](docs/E2E.md) for prerequisites, troubleshooting and manual acceptance testing.
