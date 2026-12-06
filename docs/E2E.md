# End-to-end testing (Linux / Ubuntu)

## 1. Prerequisites

Run from your normal login account, not a root shell. Use a disposable development machine or VM if possible: the test starts two temporary SSH daemons as root, then runs the bridge and remote commands as your login user. Review tests/e2e.py before granting sudo. No production SSH configuration or existing authorized_keys is changed.

Install missing system packages:

```sh
sudo apt update
sudo apt install git openssh-client openssh-server python3 jq util-linux coreutils
```

Linux 4.13 or newer, Rust 1.89 or newer, cargo and just must already be installed.

```sh
rustc --version
cargo --version
just --version
command -v git ssh ssh-keygen python3 stty
sudo -v
sudo sh -c 'command -v sshd; command -v runuser'
sudo install -d -o root -g root -m 0755 /run/sshd
```

At the sudo password prompt enter your normal Linux account password and press Enter. No characters are displayed while typing. Do not enter your SSH key passphrase. If sudo is denied, ask your administrator or use a disposable VM; do not weaken sudo or SSH authentication.

## 2. Update and build

From the source checkout:

```sh
just rbuild
```

If your source remote is called origin instead of github, substitute origin for github (the existing build.py workflow expects github). Run from the intended checked-out branch. Confirm compilation, unit tests and Clippy succeed (18 tests at the verified 093d652 baseline). The E2E target builds release binaries itself, so installation is not required for that target.

## 3. Run the automated test

```sh
sudo -v
just e2e
```

Do not run sudo just e2e: Cargo should build as your normal user. The recipe invokes sudo only for the Python harness. It creates a temporary bare Git repository, initializes main, creates separate client/server clones, generates ephemeral keys and known_hosts, starts two loopback-only sshd instances on dynamically allocated ports, and launches gitsshserver. No GitHub queue or manual SSH setup is needed.

Expected progress (Git initialization messages may also appear):

```text
Testing binary stdin/stdout
Testing stderr and exit status
Testing interactive PTY shell
PASS: real SSH through Git in both directions
```

The binary test checks 76,800 bytes exactly, the second checks stderr and status 23, and the third opens a PTY shell, executes printf and exits. Each SSH invocation has a 100-second timeout. Allow several minutes for the full run. The PASS line and exit status zero are the success criteria, not merely a successful build.

## 4. Capture failures

In Bash:

```sh
sudo -v
set -o pipefail
just e2e 2>&1 | tee /tmp/gitssh-e2e.log
echo "test status: $?"
```

Send the complete log, rustc --version and git rev-parse --short HEAD when reporting a failure. Review logs for private data first. The harness prints daemon and worker logs on failures and attempts to stop processes and remove its temporary directory on exit.

| Symptom | Action |
| --- | --- |
| sudo authentication prompt | Enter your Linux password; Ctrl+C aborts before the test starts. |
| Missing dependency: sshd | Install openssh-server and check sudo PATH. |
| Missing privilege separation directory | Create /run/sshd using the command in section 1. |
| Permission denied (publickey) | Inspect daemon logs; verify your account has a usable login shell and is permitted by local PAM/account policy. |
| Address already in use | Retry; dynamic port allocation can race another process. |
| Timeout or assertion failure | Save full logs; this is a test failure, not a reason to disable host-key checking. |

## 5. Manual interactive acceptance test (optional)

The automated test tears down its infrastructure; it does not leave an endpoint for manual login. For a separate persistent test use the Setup section of README.md with a dedicated private queue and an already configured virtual sshd and real SSH target. Start gitsshserver with --poll 1 --timeout 3600 and configure the forced gitssh command with --poll 1 --timeout 3660.

From another terminal connect using ssh -tt bridge@virtual-host (replace the account and host with your actual configured endpoint). Run:

```sh
printf 'interactive OK\n'
pwd
tty
sleep 30
```

Press Ctrl+C during sleep, check that the shell remains usable, then type exit. Try command editing and a full-screen application if desired. Record latency, rendering issues and exit behavior. Resize the local terminal and run `stty size` remotely to check propagation. Initial dimensions and resize forwarding are implemented, but full-screen rendering and resize behavior have not yet been verified end to end. Never use secrets or production data in the queue.

## Current verification status

The automated test harness is implemented but has not yet been confirmed to pass. The manual test is optional and complements, not replaces, just e2e.
