# Git queue protocol

The queue is a dedicated trusted Git repository, not the source repository. Use separate client and server clones of the same initialized branch. Exactly one server process across all clones is supported; its OS lock only protects its own clone.

## Session lifecycle

Each session uses a random 128-bit hexadecimal identifier under `sessions/ID/`.

| Path | Writer | Meaning |
| --- | --- | --- |
| connect | Client | UTF-8 command; empty for login shell |
| tty, term, size | Client | Optional PTY request, terminal type and initial rows/columns |
| claimed | Server | Execution claim, published before starting SSH |
| stdin/ | Client | Ordered input packets |
| stdout/, stderr/ | Server | Ordered output packets |
| resize/ | Client | Ordered terminal size changes |
| client-heartbeat/, server-heartbeat/ | Respective endpoint | Immutable liveness markers |
| cancel | Client | Cancellation request |
| exit | Server | Numeric exit status after output EOF |
| orphaned | Server | Claimed session with unknown outcome |
| ack | Client | Output consumed and exit observed |
| retired | Server | Retirement marker |

Stream packets have zero-padded sequence names and a maximum payload of 32 KiB. Empty packets indicate EOF. Each stream batches up to 32 packets over a 40 ms collection window. Setup metadata is committed together. Readers consume local files in sequence while endpoint polling synchronizes Git.

## Failure semantics

- Identical publication retries are supported; conflicting data and duplicate paths within a batch are rejected.
- Committed but unpushed packets can be recovered by refresh. A process crash before commit can leave an incomplete batch; there is no transaction journal or automatic reconstruction of lost input.
- Interrupted rebases are aborted. An existing Git index lock requires operator inspection; it is never automatically removed.
- Claimed sessions are not replayed after server failure. The remote outcome may be unknown. This is not a distributed exactly-once execution guarantee.
- Cancellation and heartbeat expiry terminate the local SSH subprocess when observed; remote descendants may survive.
- Git calls have a maximum 10-second subprocess budget, publication retries at most 60 seconds. Heartbeat expiry is 60 seconds and heartbeat publication interval is 10 seconds. These are not hard real-time guarantees.
- Session retention is opt-in via GITSSH_RETENTION_SECONDS. Acknowledged completed sessions can have payloads removed from the current tree. Terminal markers remain; history is not erased.

## Trust boundary

Queue writers can request commands as the configured remote SSH account. Use a private dedicated queue, restricted SSH accounts and strict host-key verification. Git history retains transmitted data. Do not send secrets. There is no end-to-end queue encryption, reconnect, SSH forwarding or SFTP support.

## Acceptance status

At source revision 093d652, the user-reported release build, 18 unit tests and binary Clippy checks passed. Real SSH E2E and manual interactive validation remain outstanding. See [E2E.md](E2E.md). Do not treat successful unit tests as proof of operational SSH correctness.
