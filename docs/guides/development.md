# Development setup

Code is written and compiled on the Mac and runs on the host. machinesdancing is installed on hosts from `ansible/`, using an inventory kept outside this repo (below).

| Machine | Role |
|---|---|
| **Mac** (Apple Silicon) | Editing, compiling, linting, running Ansible. Not managed by Ansible; set up by hand with the steps below. |
| **The host** (x86_64, Ubuntu Server) | Runs VMs and the tests that need them. What machinesdancing needs on it is installed by `ansible/`; the machine itself is yours. Has no compilers. |

## Mac setup

Prerequisites: [Homebrew](https://brew.sh), and SSH access to the host with your key. Name the host
for the scripts and the test runner once: `export MD_HOST=host.example.net` (an SSH name that works
without a password; see [`ansible/README.md`](../../ansible/README.md)).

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
   ansible-galaxy collection install -r ansible/requirements.yml
   ```

## How building and testing works

- **Linux by default.** `.cargo/config.toml` sets the build target to `x86_64-unknown-linux-musl`
  and links with `rust-lld`, which ships with Rust. Plain `cargo build`, `cargo clippy` and your
  editor's rust-analyzer all target Linux. jete is Linux-only (KVM, the jailer, vsock, cgroups),
  so building for macOS is neither possible nor useful.
- **Static binaries.** musl links everything in, so a binary runs on the host and inside any guest
  image as-is.
- **Tests run on the host.** `.cargo/config.toml` sets [`scripts/host-run`](../../scripts/host-run)
  as the cargo *runner*. It copies each compiled test or binary to the host over SSH, runs it there
  with the same arguments, streams the output back and passes the exit code through. `cargo test`
  and `cargo run` on the Mac therefore execute on the host.
- **Only the test binary travels.** The runner copies the compiled test and nothing else, so a test
  must not reach for files on the machine that built it:
  - no `env!("CARGO_BIN_EXE_…")`: that's a path on the build machine. Call the library instead, or
    test the CLI's parsing in its own crate's unit tests;
  - no files read at run time through `CARGO_MANIFEST_DIR` (scripts, schemas, fixtures): compile them
    in with `include_str!`/`include_bytes!` and write them to a temp dir if a program needs a path;
  - no process searched by a pattern across the whole machine (`pgrep -f`): put a per-run marker in
    the command line, since several runs may share the host.
  In a VM (Linux without `MD_HOST`) the binary runs in place, where these paths do exist, so a test
  that breaks the rule passes there and fails on the host. Run it once with `MD_HOST` before review.
- **The host needs no GitHub access.** Binaries are copied over SSH. Nothing is cloned there.

The smoke test `crates/jete/tests/host.rs` checks that tests really run on a Linux host with
`/dev/kvm`. If it fails, the runner is not reaching the host.

Tests that boot VMs need root and a current guest image, so they are marked `#[ignore]` and run
on request:

```bash
scripts/build-rootfs                                          # after changing jete-agent or images/
JETE_RUN_SUDO=1 cargo test -- --ignored --nocapture           # boots jailed VMs; prints time-to-ready
```

The tests that boot VMs use the library directly, and `crates/jete/tests/daemon_vm.rs` runs the daemon inside
the test on its own socket (disconnecting mid-`exec`, restarting, events, concurrent `run`s), so an installed
`jete.service` is not disturbed. `crates/jete/tests/daemon.rs` checks the protocol's refusals with no VM.

regisseur's SSH tests (`crates/regisseur/tests/ssh.rs`) run an unprivileged `sshd` on a high port as the
current user, with a fake `sudo` that records its argv, and test the remote `Host` and `agent-credentials
--to` against it. They need `sshd`, `ssh` and `ssh-keygen`, as the host has; where they're missing the tests
say so and pass, unless `MD_REQUIRE_SSHD=1` is set, which makes that a failure. The web app's
(`crates/webapp/tests/pool.rs`) test its read of another host's barre two ways. The pool tests put a
stand-in for the forwarder's socket in front of a second test barre (through the real `barre viewer-proxy`
code), and stopping and starting it makes the host unreachable and reachable. The host test (also gated
by `MD_REQUIRE_SSHD=1`, and needing `systemd-run` and a running systemd) runs the forwarder's `ssh` under
`systemd-run` with the forwarder unit's sandbox properties, to a test `sshd` whose forced command is the test
binary acting as the proxy, by the name `localhost`, and checks a viewer answer and that a wrong pinned
host key is refused. Run it through `scripts/host-run` (`MD_HOST`); as root it uses the system manager,
otherwise the user's.

The network tests (`crates/jete/tests/net.rs`) also need IPv4 forwarding on the host (the
`network` Ansible role) and internet access from it: a networked VM reaches `1.1.1.1`. barre's
tests (`crates/barre/tests/vm.rs`) need the same, and `curl` in the guest image; they run barre
inside the test, on its own port and policy directory, so an installed barre is not disturbed.
mime's (`crates/mime/tests/vm.rs`) run the bus inside the test too, on its own directories; the
guest side is Python, so they don't need mime in the image. Its other tests
(`crates/mime/tests/bus.rs`) need neither root nor a VM.

### Running `jete`

On the host, `jete` is installed as `/usr/local/bin/jete`, and `jete.service` runs `jete serve` as root.
The daemon owns the VMs and listens on `/run/jete/jete.sock` (mode 0660, group `jete`); every other
`jete` command is its client, so it needs the socket, not root: the SSH user is in the `jete` group, or use
`sudo`. With no daemon, `jete` says so and exits 1 (`sudo systemctl status jete`, `sudo journalctl -u jete`).
Restarting the service (an upgrade does) leaves VMs running and stopped ones stopped, and ends sessions in
progress: regisseur's `sudo jete exec` for an agent's turn is one, so a deploy that restarts jete cuts
the turns in progress short, and `scripts/deploy` asks first, as it does for regisseur (`--yes` skips the
question). `--socket PATH` or `JETE_SOCKET` points the client at another socket.

```bash
id=$(sudo jete run)              # boots a VM; prints its id, and "ready in N ms" on stderr
sudo jete ls
sudo jete exec $id -- uname -a   # stdin, stdout, stderr and the exit code pass through
sudo jete shell $id              # interactive; exit the shell to leave
sudo jete stop $id               # syncs the guest's disk, shuts it down cleanly (kill after 10 s, and it says so);
                                 # keeps its disk, id, user and address; the tap, rules and cgroup go
sudo jete start $id              # boots it again from its disk; prints "ready in N ms"
sudo jete rm $id                 # removes a running or a stopped VM
sudo jete events                 # a line per change: "<id> started|stopped|exited|removed" (--json for objects);
                                 # "exited" is a VM whose process ended without a stop or rm
sudo jete inspect $id            # one VM's record, as JSON
```

An `exec` or `shell` lasts as long as its connection: kill the client and the daemon ends the session, and
jete-agent kills the process in the guest. `run`, `stop`, `start` and `rm` finish even if the client goes.

`jete ls` shows `running` or `stopped` for each VM (`--json` too); a VM whose process is gone, as after a
host reboot, is `stopped`, and `jete start` brings it back. Stopping a stopped VM does nothing; starting a
running one is an error. Files in the jail that the caller made, such as vsock listener sockets, don't
survive a stop: make them again after `start`.

**The host's slots.** `max_vms` in `/etc/jete/jete.toml` is the most VMs the host runs at once, whichever
instance starts them. Ansible writes it only when you set `jete_max_vms`, or `pool_memory_mib` (divided by a
VM's size plus `jete_vm_overhead_mib`); unset, there is no limit and a deploy changes nothing. Set the budget
when a second instance shares the host. Past it `jete run` and `jete start` fail with "the host runs its N VMs
(max_vms)" and exit code 75; stopped VMs don't count. `jete ls --json` is `{"max_vms": N, "running": N, "vms": [...]}`
(`max_vms` is null with no limit). regisseur waits for a slot on exit 75, as at its own `max_agents`.
The daemon's tests of it run without a VM (`max_vms = 0`); the ones with VMs are in `daemon_vm.rs`.

To install or update it, build a release on the Mac and copy it over with Ansible:

```bash
scripts/install-jete --check --diff   # dry run
scripts/install-jete                  # build, then install on the VM hosts
```

`scripts/install-jete` also installs and restarts the service. From the Mac, run your working copy on the host
through the runner instead, without installing it (the installed daemon must be running; the `jete` command
is its client):

```bash
alias jete='JETE_RUN_SUDO=1 cargo run -q --bin jete --'   # in the repo; add to your shell if you like
jete ls
```

### Running barre

barre, the egress gateway ([barre.md](../design/barre.md)), runs on the host as the `barre` service, installed
with `scripts/install-barre`. That also installs `barre-vm` in `/usr/local/bin`, a short script
(source: `ansible/roles/barre/templates/barre-vm.j2`) that boots a VM behind the service with a
policy, and removes both:

```bash
id=$(sudo barre-vm run example.com github.com:22)   # jete run --egress-proxy 15001, then barre allow
sudo jete exec $id -- curl -sI https://example.com
sudo barre ls                                       # policies: address, VM, rules
journalctl -u barre -o cat -f                       # every query and connection, with its decision
sudo barre log --vm $id --since 1h --refused        # the same, from its record, as JSON lines
sudo barre-vm stop $id                              # barre revoke, mime detach, then jete stop
sudo barre-vm start $id example.com github.com:22   # jete start, then barre allow with the same rules
sudo barre-vm rm $id                                # barre revoke, then jete rm
```

barre keeps a record of every line it logs: `/var/lib/barre/record/YYYY-MM-DD.jsonl` (UTC), a file
per day, readable by root and the `barre` group, as `barre log` reads it. Files older than
`barre_record_days` (90 by default, an Ansible variable) are deleted. The record is what the web app's
egress view and refusals read; it survives a restart of barre. If the disk can't be written, barre
goes on and says so in the journal, once a minute, with how many lines it lost.

From the Mac, run your working copy on the host through the runner instead, as with `jete`:

```bash
alias barre='JETE_RUN_SUDO=1 cargo run -q --bin barre --'   # in the repo; add to your shell if you like
barre ls
```

`ls`, `allow` and `revoke` act on the service's policies, which it picks up within half a second.
`serve` needs its own port and policy directory, since the service holds port 15001; start VMs
for it with that port and give it their policies by hand, as `barre-vm` would:

```bash
ssh "$MD_HOST" sudo mkdir -p /run/barre-dev
barre --policies /run/barre-dev serve --port 15002   # in one terminal; Ctrl-C stops it

# in another:
id=$(jete run --egress-proxy 15002)
addr=$(ssh "$MD_HOST" ip -4 -br addr show jete-$id | awk '{print $3}'); addr=${addr%/*}
barre --policies /run/barre-dev allow $addr --vm $id example.com
jete exec $id -- curl -sI https://example.com
jete rm $id
```

### Running mime

mime, the message bus ([mime.md](../design/mime.md)), runs on the host as one service per instance,
`mime@NAME` (NAME is the `name` in the instance's `instance.toml`), installed with
`scripts/install-mime`. It keeps its record and inboxes in `/var/lib/mime/NAME`, and its control
socket in `/run/mime/NAME`, which only root can use. `sudo mime` on the host talks to it as the
human; with one instance on the host that is all it takes, and with several, `--instance NAME` says
which (a flag, because `sudo` drops the environment). In a VM, `mime` talks to its bus over vsock,
as the VM, once the VM is attached:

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
sudo mime ls --instance NAME         # any host command takes --instance; optional with one instance
journalctl -u mime@NAME -o cat
```

The guest image has `mime` and its skill once it's rebuilt (`scripts/build-rootfs`). The service
keeps each VM's socket in systemd's file descriptor store, so restarting it (installing a new
build does) keeps VMs attached.

### Running regisseur

regisseur, the control plane ([regisseur.md](../design/regisseur.md)), runs on the host as a `regisseur@NAME` service per instance, under its own user, installed with `scripts/install-regisseur`, which needs
`MD_INSTANCE`: it reads the instance's repo and regisseur's App from it, for this run only. It keeps
its clones and its agents' state in `/var/lib/regisseur/NAME`, and its sockets in
`/run/regisseur/NAME`; its configuration is `/etc/regisseur/NAME.toml`. `regisseur ls`, `show`, `stop` and
`follow` take `--instance NAME`, which may be left out while the host has one. A second instance is another
entry in `md_instances` (name, repo, github_app) in the inventory; its setup in full is
[a section of the getting-started guide](getting-started.md#a-second-instance-on-the-host). What it may run as root is in `/etc/sudoers.d/regisseur`. Setting it up, and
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
| mime | `/run/mime/NAME/viewer.sock` | `log`, `follow`, `ls`, and `send` of type `answer` only, as `human` whatever the request says (recorded with `"via": "viewer"`) |
| barre | `/run/barre/viewer/viewer.sock` | `recent`, `log` and `follow` of its log; nothing else |
| regisseur | `/run/regisseur/NAME/viewer.sock` | `ls`, `show`, `follow`, `events` and `stop`; nothing else |

To check on the host that a member of the group can do what it should and nothing else, run a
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
vq /run/mime/NAME/viewer.sock '{"op":"ls"}'                 # {"ok":true,"vms":[...]}
vq /run/mime/NAME/viewer.sock '{"op":"inbox"}'              # {"ok":false,"error":...}: refused
vq /run/barre/viewer/viewer.sock '{"op":"recent","n":3}' 3   # up to 3 log lines
vq /run/barre/viewer/viewer.sock '{"op":"allow"}'      # {"ok":false,"error":"the viewer socket may only: recent, log, follow"}
vq /run/regisseur/NAME/viewer.sock '{"op":"ls"}'            # the tickets, slots and queue
vq /run/regisseur/NAME/viewer.sock '{"op":"pause"}'         # {"ok":false,"error":"... may only ..."}
```

To check mime's one write, answer a question an attached VM has asked (find it with
`sudo mime inbox`, or `sudo mime log`), as the group, and see the record say who sent it:

```bash
vq /run/mime/NAME/viewer.sock '{"op":"send","type":"answer","to":"VM_ID","refs":["QUESTION_ID"],"body":{"text":"Yes."}}'
sudo mime log | tail -1              # "from": "human", "via": "viewer"
```

It sends as the human only: the same send with `"as": "system"` is refused, not sent as the
human's:

```bash
vq /run/mime/NAME/viewer.sock '{"op":"send","type":"answer","to":"VM_ID","refs":["QUESTION_ID"],"as":"system","body":{"text":"Yes."}}'
# {"ok":false,"error":"the viewer socket sends as the human only"}
```

Last, a user outside the group must not get in. This should fail with `Permission denied`:

```bash
sudo -u nobody python3 -I -c 'import socket; socket.socket(socket.AF_UNIX).connect("/run/mime/NAME/viewer.sock")'
```

Do the same for the other two sockets. The group itself shows with `ls -l /run/mime/NAME/viewer.sock
/run/barre/viewer/viewer.sock /run/regisseur/NAME/viewer.sock`: `srw-rw----`, owned by the tool's user,
group `webapp`.

### Running the web app

The web app's server, `webapp` ([design](../design/web-app.md); [using it](web-app.md)), is the human's view of the
tools through their [viewer sockets](#the-viewer-sockets). It's a crate, `crates/webapp`, on hyper.
It reads tickets, a ticket's messages, a merged event stream and each VM's egress, and it has the
two writes: `answer` (an agent's question, as the human) and `stop` (a ticket). A write needs a
token from `GET /api/session` in the `X-CSRF-Token` header, the app's own `Origin`, and a JSON body
of at most 160 KiB.

Build and test it anywhere, with no Node:

```bash
cargo build -p webapp
cargo test -p webapp       # Host and Origin checks, tokens, writes, headers, routes and SSE against fake sockets
```

The front end is in `web/` (React and TypeScript on Vite, Tailwind, Radix primitives). Node is for
the build machine only: The host gets the static binary, with `web/dist` embedded in it.

Node **22.18 or later** (`engines` in `web/package.json`, enforced by `.npmrc`): the tests are
TypeScript files that Node runs itself, and `node --test` takes glob patterns from 21. An older
Node fails `npm ci` saying so.

```bash
cd web
npm ci --ignore-scripts    # from package-lock.json; no install scripts run
npm run build              # types, the licenses check, then Vite: writes web/dist
npm test                   # Node's own test runner: contrast of the colour tokens, the SSE parser
                           # and its reconnects, the views rendered with hostile text, the licenses
```

`npm test` builds the app once, shares it between the browser tests, and runs one test file at a
time (about 1.3 GB at its peak; at three at a time it was 2.3 GB). A worker's VM has 3 GiB, and the
Claude CLI runs in it too. **A test run killed with 137 means the VM ran out of memory**: run fewer
things at once.

The build fails if a library's license isn't MIT or as permissive (`web/scripts/licenses.ts`), or if
`web/LICENSES.md` (every library's version and license, from the lock file) is out of date: after
changing a dependency, run `npm run licenses -- --write` and commit it. Add a library only if
the design names it ([web-app.md](../design/web-app.md#decisions)); ask first otherwise. The style
guide's start (tokens, type, motion) is `web/STYLE.md`.

`web/dist` is embedded when `cargo` builds `webapp`; without it the binary serves the API and, at
`/`, a plain page saying the front end isn't built. `cargo` runs the crate's `build.rs` again on
each build while `web/dist` is missing, which costs a recompile of `webapp` only.

To work on the front end against a local server, run the server on an address of this machine
that isn't loopback (it refuses `127.0.0.1`, `0.0.0.0` and `10.200.0.0/16`: the LAN address of
your laptop will do), with the viewer sockets of a tool set that's running, or fakes:

```bash
cargo run -p webapp -- serve --config /tmp/webapp.toml      # listen = "192.168.1.20:8080", say
cd web && WEBAPP_URL=http://192.168.1.20:8080 npm run dev   # http://localhost:5173, /api proxied
```

The dev server's proxy sets `Host` and `Origin` to the server's own, so its checks pass as they do
for a browser on the real address. To look at the built page as the binary serves it, open the
server's address instead, after `npm run build` and a `cargo build`. A tool whose socket is missing
is shown as down in the page and the rest keeps working: stop one to see it.

It runs as `webapp serve --config FILE`, with a TOML file:

```toml
listen = "100.64.1.2:8080"            # the one address; never loopback, 0.0.0.0 or 10.200.0.0/16
allowed_hosts = ["host.example.ts.net"]   # names besides the address; any other Host is refused
barre_socket = "/run/barre/viewer/viewer.sock"

[[instances]]                         # one per instance on the host; the names are the instances' own
name = "NAME"
regisseur_socket = "/run/regisseur/NAME/viewer.sock"
mime_socket = "/run/mime/NAME/viewer.sock"
```

A file from before several instances, with `regisseur_socket` and `mime_socket` at the top and no
`[[instances]]`, still loads, as one instance named after its sockets' directory.

Installing it on the host (a release build, through `ansible/webapp.yml`; the role is
`ansible/roles/webapp`):

```bash
scripts/install-webapp --check --diff   # dry run
scripts/install-webapp
```

The role makes the user `webapp` (in the group `webapp`, which owns the three viewer sockets),
writes `/etc/webapp/config.toml` from Ansible variables, and runs the `webapp` service, sandboxed:
a read-only filesystem, no capabilities, a system call filter, `RestrictAddressFamilies=AF_INET
AF_UNIX`, and `IPAddressDeny=any` with `IPAddressAllow` for its address and the tailnet's range
(the clients' addresses; see the variables). Its variables, in `roles/webapp/defaults/main.yml`:
`webapp_listen_address` (empty: the host's `tailscale ip -4`), `webapp_port` (8080),
`webapp_allowed_hosts` (the MagicDNS name, say), barre's socket path and
`webapp_client_ranges`. Each instance's two sockets come from `md_instance_list`. The tools must run with `--viewer-group webapp`
(`scripts/install-mime`, `install-barre` and `install-regisseur` do).

To check it on the host, from the laptop on the tailnet (`ADDR` is the listening address):

```bash
systemctl status webapp; journalctl -u webapp -o cat       # running; one line per request
curl -si http://ADDR:8080/ | head -20                      # 200, with the CSP and the other headers
curl -s http://ADDR:8080/api/instances                     # the instances' names
curl -s http://ADDR:8080/api/i/NAME/tickets                # NAME's tickets (/api/tickets with one instance)
curl -s http://ADDR:8080/api/i/NAME/tickets/TICKET/messages  # the ticket's messages
curl -sN http://ADDR:8080/api/i/NAME/stream                # events as they happen; Ctrl-C
curl -s "http://ADDR:8080/api/i/NAME/egress?vm=VM_ID&n=5"  # barre's last decisions for a VM of NAME
curl -si -H 'Host: evil.example' http://ADDR:8080/         # 403
curl -si -H 'Origin: http://evil.example' http://ADDR:8080/api/tickets   # 403
sudo systemctl stop mime@NAME; curl -si http://ADDR:8080/api/tickets/TICKET/messages | head -1   # 503, and the rest still work
sudo systemctl start mime@NAME
```

To check W2 by hand (`ADDR` as above; these change nothing, each is refused):

```bash
# A POST without a token, then with a wrong one: 403, "a write needs a session token", then "isn't valid"
curl -si -X POST http://ADDR:8080/api/stop -H 'Origin: http://ADDR:8080' \
  -H 'Content-Type: application/json' -d '{"ticket":"TICKET"}' | head -1
curl -si -X POST http://ADDR:8080/api/stop -H 'Origin: http://ADDR:8080' -H 'X-CSRF-Token: wrong' \
  -H 'Content-Type: application/json' -d '{"ticket":"TICKET"}' | head -1
# With a real token but another Origin, or none: 403, "this isn't the app's own origin"
TOKEN=$(curl -s http://ADDR:8080/api/session | sed 's/.*"token":"\([0-9a-f]*\)".*/\1/')
curl -si -X POST http://ADDR:8080/api/stop -H 'Origin: http://evil.example' -H "X-CSRF-Token: $TOKEN" \
  -H 'Content-Type: application/json' -d '{"ticket":"TICKET"}' | head -1
curl -si -X POST http://ADDR:8080/api/stop -H "X-CSRF-Token: $TOKEN" \
  -H 'Content-Type: application/json' -d '{"ticket":"TICKET"}' | head -1
# After `sudo systemctl restart webapp`, the old $TOKEN is refused: 403, "reload the page"
```

Then, in the browser: with a ticket whose agent has asked a question, the dashboard's "Waiting for
you" lists it with its wait; opening it shows the box under the question; the answer appears as the
human's, and `mime log` shows it from `human` with `"via": "viewer"`. On another ticket, "Stop this
ticket" asks first; confirming makes it `cancelled`, and the work repo gets regisseur's commit
"stopped by the human".

And that no µVM reaches it: from one (`id=$(sudo barre-vm run)`), `sudo jete exec "$id" -- curl -m 5
http://ADDR:8080/` must fail, with barre's refusal in `journalctl -u barre`.

The routes, all `GET`: `/api/tickets`, `/api/tickets/ID` (regisseur's `ls` and `show`),
`/api/tickets/ID/messages` (mime's record: lines to or from the ticket's agents' VMs, and lines
whose `refs` name the ticket), `/api/stream` (SSE of regisseur's events, mime's records and barre's lines), and
`/api/egress?vm=ID&n=N` and `/api/egress/stream?vm=ID` (barre's `recent`, which reads its record, and `follow`). An event of
`/api/stream` is named by its source (`regisseur`, `mime`, `barre`), carries `{"source", "id", "event"}` as
data, and has as its `id` the cursor after it, `r=<regisseur id>;m=<mime id>;b=<barre id>`, which the browser
sends back as `Last-Event-ID` to resume. A stream also says `event: status` when a tool's socket
goes or comes back, and asks it again every two seconds. A route whose tool's socket is missing is
a 503 saying which tool.

### Running Claude Code in a VM

See [claude-code.md](claude-code.md).

### Runner settings

| Variable | Default | Effect |
|---|---|---|
| `MD_HOST` | none | SSH host the runner uses; required on a Mac. On Linux without it, the binary runs in place. `JETE_HOST` still works as an alias, with a deprecation note. |
| `JETE_RUN_SUDO` | unset | Set to `1` to run the binary under `sudo` on the host, for code that needs root (the jailer). Runs unattended: the admin user has passwordless `sudo` on the host. |
| `RUST_BACKTRACE`, `RUST_LOG`, `RUST_TEST_THREADS` | | Forwarded to the host when set. |

The runner keeps one SSH connection open for 60 seconds, so a test run with many binaries does not
reconnect for each one. Uploads are gzip-compressed and named by content hash under
`~/.cache/jete-run` on the host, and kept for a day: an unchanged binary is not sent again, and
concurrent runs never overwrite each other's copies. Debug builds keep only line tables
(`[profile.dev]` in `Cargo.toml`) to stay small. An interactive terminal is passed through when you
have one, which `jete shell` needs.

## Everyday commands

From the repo root:

```bash
cargo build                 # static Linux binaries in target/x86_64-unknown-linux-musl/
cargo run --bin jete        # build on the Mac, run on the host
cargo clippy                # lint
cargo fmt                   # format
cargo test                  # compile on the Mac, run on the host
```

After a merge, install what changed on the VM hosts with one command, from a clean `main`:

```bash
scripts/deploy --dry-run    # pull, then say what it would install
scripts/deploy              # pull, then install what changed since the last deploy
```

It maps the changed paths to components and runs their `install-*` scripts in dependency order
(jete, barre, mime, regisseur, webapp; a change to the `jete` crate rebuilds barre and mime too).
Each host keeps the last deployed commit in `/var/lib/machinesdancing/deployed`, written once every
install has passed, so a failed deploy is simply run again. With no record yet it installs
everything; `--since COMMIT` tells it where the hosts are instead. `--all` and `--only NAME` choose
by hand. Before restarting regisseur or jete while an agent is in a turn, it asks (`--yes` doesn't); the
agent is told its turn was cut short and carries on. It doesn't rebuild the guest image or apply
`site.yml`: it says when they changed. regisseur's instance is `MD_INSTANCE`, or the path in
`~/.config/machinesdancing/instance`:

```bash
mkdir -p ~/.config/machinesdancing && echo ~/path/to/instance > ~/.config/machinesdancing/instance
```

Building the guest root filesystem, with fresh release builds of `jete-agent` and `mime` inside
(on the host, a few minutes; prints the new image's path):

```bash
scripts/build-rootfs
```

**Pins.** The image is a function of the release, not of the day. `images/rootfs/versions` pins
Claude Code, `gh`, Node, zig, chrome-headless-shell (with its sha256) and the Ubuntu archive as a
snapshot (`https://snapshot.ubuntu.com/ubuntu/<UTC timestamp>`, so the packages, from the release,
`-updates` and `-security`, are those of a fixed moment, security fixes included); Rust is `rust-toolchain.toml`'s. `build` takes its defaults from that file, and the
environment variable of the same name overrides one for one build (`CLAUDE_CODE_VERSION=latest
scripts/build-rootfs`; `latest`, `stable` and `lts` still work there), so a newer version can be
tried without editing the file. Checksums are checked as before. The image's `.manifest` records
the versions installed and the mirror used (`ubuntu-mirror`), so two images can be compared. A
release's image is defined by its tag: building the same tag on two hosts gives the same versions.

To move the pins on purpose, run `images/rootfs/bump` (prints what would change: Claude Code
stable, `gh` latest, Node LTS, and now as the snapshot, each checked to exist), then
`images/rootfs/bump --write`, build, run the smoke test, and commit `versions` like any other change
to the image. Zig and Chromium are not moved by it (zig follows the Mac's; Chromium's sha256 is
checked by hand).

The image has what agents need to build and test the workspace: Rust at `rust-toolchain.toml`'s
version with the musl target, zig (`ZIG_VERSION`) for `scripts/zig-cc`, gcc for
build scripts, and Node.js LTS with npm for the web app's front end, each checked against its
release's checksum and listed in the image's `.manifest`. It also has a headless browser, so an
agent can look at the web app: Chrome for Testing's `chrome-headless-shell` (linux64, no display;
Ubuntu's `chromium` is a snap and snaps don't run in the image) in `/opt/chromium`, readable by
`agent`, with the libraries it needs from the archive (Playwright's list for 26.04) and
`fonts-liberation`. `CHROMIUM_VERSION` sets its version (the one `playwright-core` in
`web/package.json` drives); the publisher gives no checksums, so `images/rootfs/versions` pins the
sha256 of that version, and a different version needs `CHROMIUM_SHA256` too (the comment there
says how to get it from a download you trust). The manifest
records the version and sha256, `CHROMIUM` in the agent's environment
(`harnesses/claude-code.toml`) is the binary's path, and the `seeing-a-page` skill tells an agent
to `npm run build` and `node scripts/shoot.mjs /tickets` in `web/` (PNGs at 1280 and 390 wide).
The VM downloads nothing for it, and barre's allowlists don't change. The build prints the
size of the files in the image at its end (`build: files in the image: …`); the Chromium part
adds the browser and its libraries to the image's files, and
the image file itself stays `ROOTFS_SIZE`, sparse. So crates that build C (barre, regisseur,
through `ring`) test in a VM with the repo's default target. In a VM, `cargo test` runs the
tests in place (`scripts/host-run` does that on Linux without `MD_HOST`), so tests that need
KVM or root fail there. The crates come from `index.crates.io` and `static.crates.io` and npm's
from `registry.npmjs.org`, which the role's `allow` must list. VMs started by `barre-vm` get 4
vCPUs and 4 GiB (`barre_vm_vcpus`, `barre_vm_mem_mib` in the barre role).

The `agent` user's Claude Code settings come from the image too
(`images/rootfs/overlay/etc/skel/.claude/settings.json`): no attribution on commits or pull
requests, since the worker's App is already their author. The empty strings, rather than
`"attribution": false`, work with every Claude Code version.

Installing `jete` on the host (release build, through `ansible/jete.yml`):

```bash
scripts/install-jete
```

Installing barre, the egress gateway, on the host as a service, with `barre-vm` (release build,
through `ansible/barre.yml`):

```bash
scripts/install-barre
```

Installing mime, the message bus, on the host as a service (release build, through
`ansible/mime.yml`):

```bash
scripts/install-mime
```

Installing the web app on the host (see [Running the web app](#running-the-web-app)): builds the
front end with Node, then the binary with it embedded:

```bash
scripts/install-webapp
```

Installing regisseur, the control plane, on the host as a service, running an instance (release
build, through `ansible/regisseur.yml`):

```bash
MD_INSTANCE=~/path/to/instance scripts/install-regisseur
```

Ansible copies files to the host piped through ssh (`transfer_method` in `ansible/ansible.cfg`),
not over sftp: some uploads over the tailnet stall for good on their exact bytes, and piped ones
go through.

### The inventory

The hosts are in **your inventory**, outside this repo: make one with `scripts/new-inventory DIR`
(it copies `templates/inventory` and says what to fill in), then point the scripts at it, either by
`MD_INVENTORY` (a path to an inventory file or directory) or by writing its path in
`~/.config/machinesdancing/inventory`:

```bash
export MD_INVENTORY=~/work/my-inventory/inventory.yml
echo ~/work/my-inventory > ~/.config/machinesdancing/inventory     # or, once
```

`scripts/install-*`, `scripts/deploy` and `scripts/md-ansible` find it that way, and stop and say so
when there is none. Managing the machine itself (users and keys, hostname, updates, Tailscale,
network cards) is the owner's; the template has optional roles for it, off by default.

Installing what machinesdancing needs on a host:

```bash
scripts/md-ansible site.yml --check --diff   # dry run
scripts/md-ansible site.yml                  # apply
```

## Releases

A release is a version tag, and only a repository admin can push one: a tag ruleset on `v*`
restricts creating, moving and deleting those tags to admins
([repo-access.md](../design/repo-access.md)). Agents never release.

Pushing the tag starts [`.github/workflows/release.yml`](../../.github/workflows/release.yml) on
GitHub's runners:

1. **Checks:** `cargo fmt --check`, clippy, `cargo test` (the tests that need KVM are ignored), and the
   web app's tests. A failure stops the release.
2. **Build:** the binaries (`jete`, `jete-agent`, `barre`, `mime`, `regisseur`, `webapp` with the
   front end embedded), static for `x86_64-unknown-linux-musl`, with the same pinned Rust and zig as
   here. Each says the tag's version (`--version`).
3. **Publish:** a GitHub release with the binaries, `SHA256SUMS` and a build provenance attestation
   for each file. A tag with a suffix (`v0.2.0-rc.1`) publishes a pre-release.

To cut one, from an up-to-date `main`:

```bash
git tag v0.2.0-rc.1 && git push origin v0.2.0-rc.1   # a pre-release, to try it
git tag v0.2.0 && git push origin v0.2.0             # the release
```

Versions are `v0.x.y` while there's no compatibility promise. The release's notes say what changed
for a host or an instance (a new setting, a removed one).

To verify a download:

```bash
gh release download v0.2.0 --repo OWNER/machinesdancing --dir rel && cd rel
sha256sum -c SHA256SUMS
gh attestation verify regisseur --repo OWNER/machinesdancing
```

### Installing and upgrading a release

An inventory installs a release instead of building from source. In its `group_vars/all.yml`:

```yaml
machinesdancing_version: v0.1.0-rc.1    # a release tag, or `source` (the default)
```

With a tag, the host playbook (`ansible-playbook host.yml` in the inventory, or
`scripts/md-ansible site.yml`) downloads that release's binaries, checks each against its
`SHA256SUMS`, installs jete, barre, mime, regisseur and the web app (`machinesdancing_components`
picks fewer) and starts their services. Check out the same tag beside the inventory: the roles and
the guest image's recipe come from there.

**Upgrading** is changing the version and running the playbook again. regisseur is stopped before
mime is replaced and started after, so an old regisseur never meets a new mime. **Agents mid-turn have
the turn cut short; regisseur redoes it.** Nothing a turn had committed is lost, but run it when a
restart is cheap.

**The guest image** is never released: the roles build it on the host (minutes), with the release's
`jete-agent` and `mime`, trusting barre's CA. It is built when there's no image for the version yet;
force it with `-e guest_image_rebuild=true`. Its `.manifest` records the sha256 of `jete-agent`, which
matches the release's `SHA256SUMS`.

**`source`** is how this guide works otherwise: `scripts/install-*` and `scripts/deploy` build on the
Mac and install through the same roles, and `scripts/build-rootfs` builds the image from the Mac.
`scripts/deploy` is for `source`; with a release, the version is the deploy.

**Switching back to `source`:** set `machinesdancing_version: source` and run `scripts/deploy --all`. Installing a release removes deploy's record (`/var/lib/machinesdancing/deployed`), so a deploy installs everything, not only what changed; deploy writes `source` to `/var/lib/machinesdancing/version`, so the two records agree. See
[ansible/README.md](../../ansible/README.md#installing-and-upgrading-a-release).

## Conventions

- Work on a branch and open a pull request. Nothing goes to `main` directly.
- What machinesdancing installs on a host changes only through `ansible/`; the rest of the machine through your inventory. Never edit configuration on the host by hand.
- Secrets never live in the repo. See *Environment variables* in [`ansible/README.md`](../../ansible/README.md).

## The several-tabs test

`web/scripts/one-stream.test.ts` (6 tabs of one browser share one stream) runs in `npm test` only
when `CHROMIUM` is set; it builds the app into a temporary directory itself. After
`npx playwright-core install chromium`:

```sh
CHROMIUM=$(node -e 'import("playwright-core").then(p=>console.log(p.chromium.executablePath()))') node --test scripts/one-stream.test.ts
```
