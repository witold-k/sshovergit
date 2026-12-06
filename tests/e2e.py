#!/usr/bin/env python3
"""Real loopback SSH + Git integration test; requires OpenSSH server and root."""
import os
import pathlib
import shutil
import socket
import subprocess as sp
import tempfile
import time
import pwd

def run(*args, **kw):
    return sp.run(args, check=True, **kw)

def port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]

def main():
    if os.geteuid() != 0:
        raise SystemExit("Run via sudo (isolated sshd instances require root)")
    for tool in ("git", "ssh", "sshd", "ssh-keygen"):
        if not shutil.which(tool):
            raise SystemExit(f"Missing dependency: {tool}")
    import sys
    client, server = map(lambda x: str(pathlib.Path(x).resolve()), sys.argv[1:3])
    user = os.environ.get("SUDO_USER") or pwd.getpwuid(os.getuid()).pw_name
    uid = pwd.getpwnam(user).pw_uid
    gid = pwd.getpwnam(user).pw_gid
    if uid == 0:
        raise SystemExit("Invoke sudo from a non-root account")
    with tempfile.TemporaryDirectory(prefix="gitssh-e2e-") as tmp:
        p = pathlib.Path(tmp)
        os.chown(p, uid, gid)
        def as_user(*args, **kw):
            return run("runuser", "-u", user, "--", *map(str,args), **kw)
        def git(*args):
            as_user("git", *args, stdout=sp.DEVNULL)
        git("init", "--bare", "--initial-branch=main", p/"queue.git")
        git("clone", p/"queue.git", p/"client")
        git("-C", p/"client", "-c", "user.name=test", "-c", "user.email=test@localhost", "commit", "--allow-empty", "-m", "init")
        git("-C", p/"client", "push", "origin", "main")
        git("clone", p/"queue.git", p/"server")
        as_user("ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-f", p/"key")
        key = (p/"key.pub").read_text().strip()
        processes = []
        logs = []
        try:
            def daemon(name, forced=None):
                n = port()
                host = p/(name+"_host")
                run("ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-f", str(host))
                auth = p/(name+"_authorized")
                auth.write_text((f'restrict,pty,command="{forced}" ' if forced else "restrict,pty ") + key + "\n")
                os.chmod(auth, 0o644)
                conf = p/(name+".conf")
                conf.write_text(f"Port {n}\nListenAddress 127.0.0.1\nHostKey {host}\nPidFile {p/name}.pid\nAuthorizedKeysFile {auth}\nStrictModes no\nPasswordAuthentication no\nKbdInteractiveAuthentication no\nUsePAM yes\nPermitRootLogin no\nAllowUsers {user}\nAllowTcpForwarding no\nX11Forwarding no\n")
                log = open(p/(name+".log"), "wb")
                logs.append(log)
                proc = sp.Popen([shutil.which("sshd"), "-D", "-e", "-f", str(conf)], stderr=log)
                processes.append(proc)
                for _ in range(100):
                    if proc.poll() is not None:
                        raise RuntimeError((p/(name+".log")).read_text())
                    try:
                        with socket.create_connection(("127.0.0.1", n), timeout=.1):
                            break
                    except OSError:
                        time.sleep(.1)
                else:
                    raise RuntimeError("sshd startup timeout")
                pub = host.with_suffix(".pub").read_text().split()
                with open(p/"known_hosts", "a") as out:
                    out.write(f"[127.0.0.1]:{n} {pub[0]} {pub[1]}\n")
                return n
            remote = daemon("remote")
            virtual = daemon("virtual", f"{client} --repo {p/'client'} --poll 1 --timeout 90")
            # SSH options for the worker via a private PATH wrapper, no user config changes.
            wrapper = p/"ssh"
            wrapper.write_text(f'#!/bin/sh\nexec {shutil.which("ssh")} -F /dev/null -p {remote} -i {p/"key"} -o IdentitiesOnly=yes -o UserKnownHostsFile={p/"known_hosts"} "$@"\n')
            wrapper.chmod(0o755)
            log = open(p/"worker.log", "wb")
            logs.append(log)
            processes.append(sp.Popen(["runuser","-u",user,"--","env",f"PATH={p}:{os.environ['PATH']}",server,"--repo",str(p/"server"),"--target",f"{user}@127.0.0.1","--poll","1","--timeout","75"], stdout=log, stderr=log))
            ssh = ["runuser","-u",user,"--",shutil.which("ssh"),"-F","/dev/null","-p",str(virtual),"-i",str(p/"key"),"-o","IdentitiesOnly=yes","-o",f"UserKnownHostsFile={p/'known_hosts'}","-o","StrictHostKeyChecking=yes"]
            dest = f"{user}@127.0.0.1"
            print("Testing binary stdin/stdout", flush=True)
            data = bytes(range(256))*300
            result = sp.run(ssh+["-T",dest,"cat"],input=data,capture_output=True,timeout=100)
            assert result.returncode == 0 and result.stdout == data, (result.returncode,result.stderr)
            print("Testing stderr and exit status", flush=True)
            result = sp.run(ssh+["-T",dest,"printf error >&2; exit 23"],capture_output=True,timeout=100)
            assert result.returncode == 23 and b"error" in result.stderr, result
            print("Testing interactive PTY shell", flush=True)
            result = sp.run(ssh+["-tt",dest],input=b"printf 'E2E_%s\\n' OK\nexit\n",capture_output=True,timeout=100)
            assert result.returncode == 0 and b"E2E_OK" in result.stdout, result
            print("PASS: real SSH through Git in both directions", flush=True)
        except BaseException:
            for log in logs:
                log.flush()
                print(pathlib.Path(log.name).read_text(errors="replace")[-12000:])
            raise
        finally:
            for proc in reversed(processes):
                if proc.poll() is None:
                    proc.terminate()
                    try:
                        proc.wait(timeout=5)
                    except sp.TimeoutExpired:
                        proc.kill()
                        proc.wait()
            for log in logs:
                log.close()

if __name__ == "__main__":
    main()
