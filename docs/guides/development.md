# Development setup

Code is written and compiled on the Mac and runs on hemlock. Hosts are configured from `ansible/`.

| Machine | Role |
|---|---|
| **Mac** (Apple Silicon) | Editing, compiling, linting, running Ansible. Not managed by Ansible; set up by hand with the steps below. |
| **hemlock** (x86_64, Ubuntu Server) | Runs VMs and the tests that need them. Configured entirely by `ansible/`. Has no compilers. |

## Mac setup

Prerequisites: [Homebrew](https://brew.sh), and SSH access to hemlock with your key (`ssh hemlock`
works without a password; see [`ansible/README.md`](../../ansible/README.md)).

1. **Install the tools:**

   ```bash
   brew install rustup ansible gh zig
   ```

   zig is the C compiler for the Linux target: barre's TLS library (`ring`) builds C, and
   `.cargo/config.toml` points it at `scripts/zig-cc`. Rust itself links with `rust-lld`, which
   comes with Rust.

2. **Put rustup on your `PATH`.** Homebrew installs it outside the default path. Add this to
   `~/.zshrc`, then open a new shell:

   ```bash
   export PATH="$(brew --prefix rustup)/bin:$PATH"
   ```

3. **Let the repo pick the toolchain.** Don't install a Rust version by hand. `rust-toolchain.toml`
   at the repo root pins the version, components and the `x86_64-unknown-linux-musl` target, and
   rustup installs exactly those the first time you run `cargo` inside the repo. Check with:

   ```bash
   rustup show
   ```

4. **Install the Ansible collections**, once:

   ```bash
   cd ansible && ansible-galaxy collection install -r requirements.yml
   ```

## How building and testing works

- **Linux by default.** `.cargo/config.toml` sets the build target to `x86_64-unknown-linux-musl`
  and links with `rust-lld`, which ships with Rust. Plain `cargo build`, `cargo clippy` and your
  editor's rust-analyzer all target Linux. jete is Linux-only (KVM, the jailer, vsock, cgroups),
  so building for macOS is neither possible nor useful.
- **Static binaries.** musl links everything in, so a binary runs on hemlock and inside any guest
  image as-is.
- **Tests run on hemlock.** `.cargo/config.toml` sets [`scripts/hemlock-run`](../../scripts/hemlock-run)
  as the cargo *runner*. It copies each compiled test or binary to hemlock over SSH, runs it there
  with the same arguments, streams the output back and passes the exit code through. `cargo test`
  and `cargo run` on the Mac therefore execute on hemlock.
- **hemlock needs no GitHub access.** Binaries are copied over SSH. Nothing is cloned there.

The smoke test `crates/jete/tests/host.rs` checks that tests really run on a Linux host with
`/dev/kvm`. If it fails, the runner is not reaching hemlock.

Tests that boot VMs need root and a current guest image, so they are marked `#[ignore]` and run
on request:

```bash
scripts/build-rootfs                                          # after changing jete-agent or images/
JETE_RUN_SUDO=1 cargo test -- --ignored --nocapture           # boots jailed VMs; prints time-to-ready
```

The network tests (`crates/jete/tests/net.rs`) also need IPv4 forwarding on the host (the
`network` Ansible role) and internet access from it: a networked VM reaches `1.1.1.1`. barre's
tests (`crates/barre/tests/vm.rs`) need the same, and `curl` in the guest image; they run barre
inside the test, on its own port and policy directory, so an installed barre is not disturbed.
mime's (`crates/mime/tests/vm.rs`) run the bus inside the test too, on its own directories; the
guest side is Python, so they don't need mime in the image. Its other tests
(`crates/mime/tests/bus.rs`) need neither root nor a VM.

### Running `jete`

On hemlock, `jete` is installed as `/usr/local/bin/jete` and runs as root:

```bash
id=$(sudo jete run)              # boots a VM; prints its id, and "ready in N ms" on stderr
sudo jete ls
sudo jete exec $id -- uname -a   # stdin, stdout, stderr and the exit code pass through
sudo jete shell $id              # interactive; exit the shell to leave
sudo jete rm $id
```

To install or update it, build a release on the Mac and copy it over with Ansible:

```bash
scripts/install-jete --check --diff   # dry run
scripts/install-jete                  # build, then install on the VM hosts
```

From the Mac, run your working copy on hemlock through the runner instead, without installing it:

```bash
alias jete='JETE_RUN_SUDO=1 cargo run -q --bin jete --'   # in the repo; add to your shell if you like
jete ls
```

### Running barre

barre, the egress gateway ([barre.md](../design/barre.md)), runs on hemlock as the `barre` service, installed
with `scripts/install-barre`. That also installs `barre-vm` in `/usr/local/bin`, a short script
(source: `ansible/roles/barre/templates/barre-vm.j2`) that boots a VM behind the service with a
policy, and removes both:

```bash
id=$(sudo barre-vm run example.com github.com:22)   # jete run --egress-proxy 15001, then barre allow
sudo jete exec $id -- curl -sI https://example.com
sudo barre ls                                       # policies: address, VM, rules
journalctl -u barre -o cat -f                       # every query and connection, with its decision
sudo barre-vm rm $id                                # barre revoke, then jete rm
```

From the Mac, run your working copy on hemlock through the runner instead, as with `jete`:

```bash
alias barre='JETE_RUN_SUDO=1 cargo run -q --bin barre --'   # in the repo; add to your shell if you like
barre ls
```

`ls`, `allow` and `revoke` act on the service's policies, which it picks up within half a second.
`serve` needs its own port and policy directory, since the service holds port 15001; start VMs
for it with that port and give it their policies by hand, as `barre-vm` would:

```bash
ssh hemlock sudo mkdir -p /run/barre-dev
barre --policies /run/barre-dev serve --port 15002   # in one terminal; Ctrl-C stops it

# in another:
id=$(jete run --egress-proxy 15002)
addr=$(ssh hemlock ip -4 -br addr show jete-$id | awk '{print $3}'); addr=${addr%/*}
barre --policies /run/barre-dev allow $addr --vm $id example.com
jete exec $id -- curl -sI https://example.com
jete rm $id
```

### Running mime

mime, the message bus ([mime.md](../design/mime.md)), runs on hemlock as the `mime` service,
installed with `scripts/install-mime`. It keeps its record and inboxes in `/var/lib/mime`, and its
control socket in `/run/mime`, which only root can use. `sudo mime` on hemlock talks to it as the
human; in a VM, `mime` talks to it over vsock, as the VM, once the VM is attached:

```bash
id=$(sudo jete run)
sudo mime attach $id --as worker <<'EOF'
{"types": {"question": {"type": "object", "required": ["text"]}},
 "channels": [{"from": "worker", "to": "human", "types": ["question"]}]}
EOF
sudo jete exec $id -- runuser -u agent -- sh -c 'echo "{\"text\": \"hi\"}" | mime send question --to human'
sudo mime inbox                      # the human's messages, one JSON line each
sudo mime log -f                     # the record: every message, accepted or refused
sudo mime ls                         # attached VMs
sudo mime detach $id                 # barre-vm rm does this too
journalctl -u mime -o cat
```

The guest image has `mime` and its skill once it's rebuilt (`scripts/build-rootfs`). The service
keeps each VM's socket in systemd's file descriptor store, so restarting it (installing a new
build does) keeps VMs attached.

### Running regisseur

regisseur, the control plane ([regisseur.md](../design/regisseur.md)), runs on hemlock as the
`regisseur` service, under its own user, installed with `scripts/install-regisseur`, which needs
`MD_INSTANCE`: it reads the instance's repo and regisseur's App from it, for this run only. It keeps
its clones and its agents' state in `/var/lib/regisseur`, and its control socket in
`/run/regisseur`. What it may run as root is in `/etc/sudoers.d/regisseur`. Setting it up, and
running tickets with it: [regisseur.md](regisseur.md).

```bash
sudo regisseur ls                    # tickets, their agents, questions waiting
sudo regisseur follow                # events as they happen
journalctl -u regisseur -o cat
```

Its Rust dependencies beyond the workspace's: `toml` (the instance), `serde-saphyr` (tickets' YAML
front matter), and `hyper`, `rustls` and `webpki-roots` as barre uses them (GitHub's API).
`regisseur check INSTANCE [--work WORK]` checks an instance's checkout and a work repo's tickets
offline; build it for the Mac to run it there:
`cargo run --target aarch64-apple-darwin -p regisseur -- check ~/path/to/instance`.

### The viewer sockets

mime, barre and regisseur each listen on a second, narrower socket for the web app
([web-app.md](../design/web-app.md#what-each-tool-adds)). Each is mode 0660 and group `webapp`
(the services are started with `--viewer-group webapp`), speaks the tool's usual protocol, one JSON
request line and then reply lines, and allows a short list of operations. Anything else is refused
with `{"ok": false, "error": ...}` and noted in the tool's journal.

| Tool | Socket | Allows |
|---|---|---|
| mime | `/run/mime/viewer.sock` | `log`, `follow`, `ls`, and `send` of type `answer` only, as `human` whatever the request says (recorded with `"via": "viewer"`) |
| barre | `/run/barre/viewer/viewer.sock` | `recent` and `follow` of its log; nothing else |
| regisseur | `/run/regisseur/viewer.sock` | `ls`, `show`, `follow`, `events` and `stop`; nothing else |

To check on hemlock that a member of the group can do what it should and nothing else, run a
client as `nobody` with group `webapp`, so it has the group's access and no other. There's no
generic client yet; this small one sends one request and prints the reply lines (`follow` never
ends, so it stops after `N` lines, 1 by default):

```bash
vq() {  # vq SOCKET REQUEST_JSON [LINES]
  sudo -u nobody -g webapp python3 -I -c '
import socket, sys
s = socket.socket(socket.AF_UNIX); s.settimeout(5); s.connect(sys.argv[1])
s.sendall(sys.argv[2].encode() + b"\n")
f = s.makefile()
for _ in range(int(sys.argv[3]) if len(sys.argv) > 3 else 1):
    line = f.readline()
    if not line: break
    print(line, end="")
' "$@"
}
```

Then, for each socket, an allowed operation works and a refused one is refused:

```bash
vq /run/mime/viewer.sock '{"op":"ls"}'                 # {"ok":true,"vms":[...]}
vq /run/mime/viewer.sock '{"op":"inbox"}'              # {"ok":false,"error":...}: refused
vq /run/barre/viewer/viewer.sock '{"op":"recent","n":3}' 3   # up to 3 log lines
vq /run/barre/viewer/viewer.sock '{"op":"allow"}'      # {"ok":false,"error":"the viewer socket may only: recent, follow"}
vq /run/regisseur/viewer.sock '{"op":"ls"}'            # the tickets, slots and queue
vq /run/regisseur/viewer.sock '{"op":"pause"}'         # {"ok":false,"error":"... may only ..."}
```

To check mime's one write, answer a question an attached VM has asked (find it with
`sudo mime inbox`, or `sudo mime log`), as the group, and see the record say who sent it:

```bash
vq /run/mime/viewer.sock '{"op":"send","type":"answer","to":"VM_ID","refs":["QUESTION_ID"],"body":{"text":"Yes."}}'
sudo mime log | tail -1              # "from": "human", "via": "viewer"
```

It sends as the human only: the same send with `"as": "system"` is refused, not sent as the
human's:

```bash
vq /run/mime/viewer.sock '{"op":"send","type":"answer","to":"VM_ID","refs":["QUESTION_ID"],"as":"system","body":{"text":"Yes."}}'
# {"ok":false,"error":"the viewer socket sends as the human only"}
```

Last, a user outside the group must not get in. This should fail with `Permission denied`:

```bash
sudo -u nobody python3 -I -c 'import socket; socket.socket(socket.AF_UNIX).connect("/run/mime/viewer.sock")'
```

Do the same for the other two sockets. The group itself shows with `ls -l /run/mime/viewer.sock
/run/barre/viewer/viewer.sock /run/regisseur/viewer.sock`: `srw-rw----`, owned by the tool's user,
group `webapp`.

### Running Claude Code in a VM

See [claude-code.md](claude-code.md).

### Runner settings

| Variable | Default | Effect |
|---|---|---|
| `JETE_HOST` | `hemlock` | SSH host the runner uses. |
| `JETE_RUN_SUDO` | unset | Set to `1` to run the binary under `sudo` on the host, for code that needs root (the jailer). Runs unattended: the admin user has passwordless `sudo` on hemlock. |
| `RUST_BACKTRACE`, `RUST_LOG`, `RUST_TEST_THREADS` | | Forwarded to the host when set. |

The runner keeps one SSH connection open for 60 seconds, so a test run with many binaries does not
reconnect for each one. Uploads are gzip-compressed and named by content hash under
`~/.cache/jete-run` on hemlock, and kept for a day: an unchanged binary is not sent again, and
concurrent runs never overwrite each other's copies. Debug builds keep only line tables
(`[profile.dev]` in `Cargo.toml`) to stay small. An interactive terminal is passed through when you
have one, which `jete shell` needs.

## Everyday commands

From the repo root:

```bash
cargo build                 # static Linux binaries in target/x86_64-unknown-linux-musl/
cargo run --bin jete        # build on the Mac, run on hemlock
cargo clippy                # lint
cargo fmt                   # format
cargo test                  # compile on the Mac, run on hemlock
```

Building the guest root filesystem, with fresh release builds of `jete-agent` and `mime` inside
(on hemlock, a few minutes; prints the new image's path):

```bash
scripts/build-rootfs
```

The image has what agents need to build and test the workspace: Rust at `rust-toolchain.toml`'s
version with the musl target, gcc for build scripts, and Node.js LTS with npm for the web app's
front end, each checked against its release's checksum and listed in the image's `.manifest`.
Not zig: barre, the one crate that builds C, isn't built in a VM. In a VM, `cargo test` runs the
tests in place (`scripts/hemlock-run` does that on Linux without `JETE_HOST`), so tests that need
KVM or root fail there. The crates come from `index.crates.io` and `static.crates.io` and npm's
from `registry.npmjs.org`, which the role's `allow` must list. VMs started by `barre-vm` get 4
vCPUs and 4 GiB (`barre_vm_vcpus`, `barre_vm_mem_mib` in the barre role).

Installing `jete` on hemlock (release build, through `ansible/jete.yml`):

```bash
scripts/install-jete
```

Installing barre, the egress gateway, on hemlock as a service, with `barre-vm` (release build,
through `ansible/barre.yml`):

```bash
scripts/install-barre
```

Installing mime, the message bus, on hemlock as a service (release build, through
`ansible/mime.yml`):

```bash
scripts/install-mime
```

Installing regisseur, the control plane, on hemlock as a service, running an instance (release
build, through `ansible/regisseur.yml`):

```bash
MD_INSTANCE=~/path/to/instance scripts/install-regisseur
```

Ansible copies files to hemlock piped through ssh (`transfer_method` in `ansible/ansible.cfg`),
not over sftp: some uploads over the tailnet stall for good on their exact bytes, and piped ones
go through.

Changing hemlock itself:

```bash
cd ansible
ansible-playbook site.yml --check --diff   # dry run
ansible-playbook site.yml                  # apply
```

## Conventions

- Work on a branch and open a pull request. Nothing goes to `main` directly.
- Hosts change only through `ansible/`. Never edit configuration on hemlock by hand.
- Secrets never live in the repo. See *Environment variables* in [`ansible/README.md`](../../ansible/README.md).
