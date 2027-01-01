# Security model

machinesdancing runs AI coding agents, each in its own Firecracker µVM. Its rule is "Don't prompt
compliance. Enforce it.": whatever must hold is enforced by the tools around the agent, not
written in its prompt ([PRINCIPLES.md](../PRINCIPLES.md), principle 1). This page says what that
covers: what is protected and from whom, each boundary and where it is in the code, what was
tested, and what does not hold.

It is a prototype. It is not hardened and has not been audited.

## What it protects, and from whom

**The attacker is the agent.** We assume that anything running in a µVM may act against us,
whether because it is:

- **confused**: it misreads its task and does the wrong thing with the access it has;
- **prompt-injected**: an issue, a web page, a dependency, a file in the repo or another message
  tells it to do something else;
- **running hostile code**: it was talked into running a script or installing a package, which
  then acts with root in the guest.

The design treats all three the same: everything in the µVM is untrusted, root in the guest and
the guest kernel included.

**What is protected**

| Asset | Against |
|---|---|
| The host and its services | A µVM reaching them, or escaping to them |
| Other µVMs | One µVM reaching another |
| The networks the host sits on (LAN, private networks) | A µVM reaching them |
| Secrets: the model token, the GitHub Apps' keys and tokens, barre's certificate authority key | A µVM reading them, or taking them anywhere |
| The repos' `main` and releases | An agent merging, pushing to `main` or releasing |
| The record: mime's log, ticket history | An agent rewriting or hiding what it did |

**Out of scope**

| | Why |
|---|---|
| A malicious or compromised host, or root on it | The host is trusted. It holds every secret and runs every check. |
| The machine you build and run Ansible from | Trusted like the host: it builds the binaries and the guest image. |
| The model provider | An outside service ([principle 17](../PRINCIPLES.md)). It sees every prompt and whatever code the agent sends it. |
| The code host (GitHub) | Trusted for the record and for enforcing rulesets. |
| Bugs in Firecracker, KVM or the Linux kernel | Upstream's. The project makes no claim beyond upstream's ([SECURITY.md](../SECURITY.md)). |
| The supply chain of the host's own tools (crates, the front end's npm packages, the OS) | Trusted once installed. The front end is built off the host; the host never runs Node. |
| Physical access to the host | Not considered. |
| More than one human | The design has one `human`; see [What doesn't hold](#what-doesnt-hold). |

## The boundaries

Each µVM has exactly two ways out, both ending at a host tool that checks them: its network link to
barre, and its vsock channel to mime. jete's vsock channel to `jete-agent` is a way in, and only the
host can use it. What the agent does with the access it gets is bounded further by its GitHub
identity and by rulesets that keep merging and releasing for the human.

### 1. The µVM: jete

| | |
|---|---|
| **Enforces** | Each agent has its own kernel under Firecracker on KVM. The jailer puts each Firecracker process in a chroot (`pivot_root`), under its own unprivileged user (from uid 300000), in a cgroup that caps memory at guest RAM plus 128 MiB, in a new PID namespace. Firecracker applies its own default seccomp filters (upstream's; jete adds none). A µVM has no network device unless one is asked for. `jete-agent`, the guest side of jete's control channel, accepts vsock connections from the host (CID 2) only. |
| **Where** | `crates/jete/src/vm.rs` (`launch`: the jailer's arguments; `UID_BASE`, `MEMORY_OVERHEAD_MIB`), `crates/jete-agent/src/main.rs`, `crates/jete-protocol`. [jete.md](design/jete.md#m1-plan). |
| **Does not stop** | An escape through a bug in Firecracker, KVM or the host kernel. Anything inside the µVM: the agent is root there in effect, and `jete exec` from the host is root in the guest. Only memory is capped by the cgroup, not CPU or disk I/O. |

### 2. The network: nftables and barre

jete owns isolation and barre owns the policy; neither reads the other's state
([barre.md](design/barre.md#who-owns-what)).

| | |
|---|---|
| **Enforces, jete** | One nftables table, `inet jete`. Per µVM, behind barre (`--egress-proxy`): all TCP, and UDP to port 53, from the µVM's own address is redirected to barre's port on the µVM's host-side address. The input chain lets in only that port, from that address; nothing from the µVM is forwarded. Other UDP, ICMP and IPv6 are dropped, and so is anything sent from another source address. Nothing can open a connection into a µVM, not even the host. If barre isn't listening, the µVM reaches nothing. The guest has no proxy settings to ignore. |
| **Enforces, barre** | **Names, not addresses.** barre answers the µVM's DNS itself: an allowed name gets a synthetic address from `198.18.0.0/15`, chosen per µVM; other record types get an empty answer; any other name gets `NXDOMAIN`. Nothing is forwarded upstream. A connection to a synthetic address is checked by its name and port against the µVM's rules; on 443 the TLS server name, and on 80 the `Host` header, must be that name. barre then resolves the name itself and refuses non-public results. A connection to a real address needs an address rule. barre knows the µVM by the address the connection comes from, never by anything it says. |
| **Enforces, credentials** | For a rule `NAME@CREDENTIAL`, barre terminates the µVM's TLS with a certificate from its own authority, offers HTTP/1.1 only, refuses a request whose `Host` isn't the name (421), removes whatever the client sent in the credential's header and sets the real one, and refuses rather than sends bare if the credential is missing (502). The value is never logged. The µVM holds only placeholders (`CLAUDE_CODE_OAUTH_TOKEN=sk-ant-oat01-placeholder-…`, `GH_TOKEN=placeholder`, a git helper answering `placeholder`). |
| **Tells the agent** | The agent's contract names its role's allow list (names only, never a credential, so it holds no secret) and says a refusal is policy, not an outage. Asking for another site is a `question` to the human, once, with a reason. The list changes only when the human edits the instance's `allow` and deploys; an agent never changes its own. |
| **Records** | One JSON line per DNS answer, per connection and per request with a credential, allowed or refused, with the reason, to the journal and to `/var/lib/barre/record/YYYY-MM-DD.jsonl` (kept `barre_record_days`, 90 by default): what the human audits, what each µVM reached and what was refused. It holds names, ports, decisions and reasons, bytes and timings, and a credential's header *name*, never a value (the same as the journal). Files are 0640 and the directory 0750, owned by `barre`: root, `barre`, and the members of the `barre` group read it, and nobody else; the web app reads it through the viewer socket (group `webapp`, read only), not the files. A disk that can't be written loses lines from the record, said once a minute in the journal, never a connection. Names are chosen by the agent: they are text. |
| **Where** | `crates/jete/src/net.rs` (`BASE_TABLE`, `PREROUTING`, `Network::rules`), `crates/barre/src/serve.rs` (`decide`, `dns_decide`), `dns.rs`, `rules.rs`, `intercept.rs`, `credentials.rs`, `ca.rs`. barre runs as its own user with no capabilities, a read-only filesystem, IPv4 and Unix sockets only and a system call filter (`ansible/roles/barre/templates/barre.service.j2`). [barre.md](design/barre.md#how-barre-decides), [jete.md](design/jete.md#egress-proxy). |
| **Does not stop** | Domain fronting through names barre passes through unread; traffic on other ports, which isn't inspected; the agent *using* a credential toward the names it is set on; data sent to an allowed destination. See [What doesn't hold](#what-doesnt-hold). An address rule reaches exactly what it names, a private address included: that is the instance's choice. |

### 3. The bus: mime

| | |
|---|---|
| **Enforces** | A µVM reaches mime over vsock port 1025, which arrives at a socket in that µVM's jail. The sender is that µVM, whatever the message says; a µVM that asks to send or read as someone else is refused. A message is accepted only if a channel in the instance lets its type go from the sender's role to the recipient's, in every attached µVM's configuration it involves, and its body matches the type's JSON Schema. Bodies are capped at 64 KiB. Everything not declared is refused with a reason the sender can act on. Every message, accepted or refused, is written to an append-only record on the host before it is delivered; a message that can't be recorded isn't sent. A µVM can read its inbox but not acknowledge it. |
| **Where** | `crates/mime/src/serve.rs` (`request`, `check`, `send`), `store.rs`, `config.rs`. mime runs as its own user with no network at all (`PrivateNetwork=yes`, Unix sockets only; `ansible/roles/mime/templates/mime@.service.j2`). [mime.md](design/mime.md#identity-from-the-socket), [mime.md](design/mime.md#endpoints-and-channels). |
| **The relay** | With a second host ([pool.md](design/pool.md#the-mime-relay)), a remote host's VMs reach their instance's mime through `mime relay` there and one SSH link to the home host, as the user `mime-relay`. Each host's key has one `authorized_keys` line, `restrict,command="mime relay-serve --instance NAME --host HOST"`: no shell, no forwarding, no other command, and the host comes from that line, never from the wire. `relay-serve` opens connections on the instance's `relay.sock` (group `mime-relay`), which takes one operation, *open a connection for VM V*; mime accepts it only if V was attached on that host, and otherwise refuses it and records it, with the host. A compromised remote host can speak for the VMs attached on it, under those VMs' own channels and schemas, and for no other; it can't read the record, the inboxes or the other VMs, can't attach or detach, and can't answer as the human: `relay.sock` has no `log`, `ls`, `send as`, attach or ack. It can still drop or delay its own VMs' messages. Per VM, a line is at most the usual limit and at most 16 connections are open. `crates/mime/src/relay.rs`, `serve.rs` (`open_remote`); `crates/mime/tests/relay.rs`. |
| **Does not stop** | What a message says. Channels decide who can reach an agent and with which types, not what it is told. Schemas check form, not meaning. Root on the host is the human (`sudo mime send`). The configuration allows agent-to-agent channels, but they are untested: milestone B2 isn't built. |

### The pool's SSH identities

With a second host ([pool.md](design/pool.md#regisseur-reaches-a-host-the-way-it-reaches-its-own)) three SSH
identities exist. Ansible makes each key and writes each public half only where it is accepted; each host's
key is pinned in a `known_hosts` file Ansible fills from the host itself, over the connection it already trusts
(not `ssh-keyscan` at run time, and never trust on first use).

| Identity | Direction, key | Accepted as | What it can do |
|---|---|---|---|
| **regisseur** | home to remote; `/etc/machinesdancing/ssh/regisseur`, owned by `regisseur`, 0600 | user `regisseur`, `restrict` (no forwarding, no tty) | Run the commands the sudoers file allows (the same file as the home host's): `barre-vm`, `jete`, `mime attach/detach/...` for each instance, and no more. |
| **agent-credentials** | home to remote; `/etc/machinesdancing/ssh/agent-credentials`, root's, 0600 | user `agent-credentials`, `restrict,command="/usr/bin/sudo -n /usr/local/bin/barre credential-serve"` | One thing: `VM NAME` and a value on standard input. `credential-serve` takes only a VM barre holds a live policy for (jete has it running) and a credential name that VM's rules give; the value is at most 16 KiB. The user's sudoers line is that one command. regisseur never sees the key or a value: `agent-credentials` runs as root through sudo. |
| **barre-remote** (the web app's forwarders) | home to remote; `/etc/machinesdancing/ssh/webapp`, owned by `barre-remote`, 0600. The web app holds no key and runs no ssh: it reads a socket per remote host (`/run/barre-remote/HOST.sock`, group `webapp`), and a forwarder unit runs the ssh, sandboxed, with no capabilities | user `webapp` (in barre's viewers' group, no sudo), `restrict,command="/usr/local/bin/barre viewer-proxy"` | Read that host's barre log, and nothing else: the forced command connects to the viewer socket and copies standard input and output, so what it can do is the socket's own operations, `recent`, `log` and `follow`, read only (no policy, no credential, no write). A compromised home web app can therefore read every host's egress record, which it can already read for the home host, and nothing more. A compromised remote host learns nothing from it: the key never leaves the home host, and the host key is pinned. |
| **mime-relay** | remote to home; `/etc/mime-relay/NAME.key` per instance, the `mime` user's | user `mime-relay`, `restrict,command="mime relay-serve --instance NAME --host HOST"` | See [the bus](#3-the-bus-mime). |

**A compromised remote host** has the credentials of the VMs it runs, while they run: barre keeps them under
`/run/barre/credentials` there, gone with the VM and at reboot, and nothing long-lived is in `/etc` (barre
already kept them in `/run`; the Claude token reaches a remote barre only through `credential-serve`). It has
no App key (those stay on the home host), and its relay key runs one forced command that speaks only for
the VMs attached on it. The keys of the other two identities are on the home host; the remote host holds
only their public halves, so it can't use them to reach anything.

**A compromised home host** has everything, as it always did.

### 4. Identity on GitHub

| | |
|---|---|
| **Enforces** | One GitHub App per role, with the least it needs: a worker has contents and pull requests, read and write, with no `workflows` or administration permission, so GitHub refuses a push under `.github/workflows/`; a lead has contents and pull requests read only; regisseur's own App has contents write and pull requests write, the write used only to post a review the human chose to post, with a token minted for that one call. Each App is installed on the instance's repos only. For each task the host mints an installation token narrowed to the task's repo, which lasts one hour, and gives it to barre, never to the µVM; it is replaced every 50 minutes. The Apps' private keys stay on the host, readable by root only. The commit author (`ROLE (µVM ID)`) is set by the host's environment. |
| **Where** | `scripts/create-github-app` (`ROLE_PERMISSIONS`), `ansible/roles/credentials/files/github-token` and `agent-credentials`, `ansible/roles/credentials/tasks/main.yml` (`/etc/machinesdancing/credentials`, mode 0700). [repo-access.md](design/repo-access.md#trust-model), [regisseur.md](design/regisseur.md#its-github-app), [lead.md](design/lead.md#security). |
| **Does not stop** | Anything the token allows on its repo: pushing to any unprotected branch, another agent's included; opening, commenting on and approving pull requests. Agents in one role share an identity, and an agent can change the commit author. Without the rulesets below, a worker's App can push to `main`, merge and push tags. |

### 5. Human authority: rulesets

| | |
|---|---|
| **Enforces** | A ruleset on `main` restricts updates to its bypass list, which is the human alone, so nobody else can push to or merge into `main`, whatever a pull request's approvals; changes come only by pull request, with a code owner's approval, and the human is the only code owner. A tag ruleset on `v*` keeps creating, moving and deleting release tags for the human. Restricting updates matters: pull request write lets an App approve and merge, and code-owner review alone didn't stop it ([why](design/repo-access.md#why-restricting-updates-not-only-reviews)). Agents propose tickets and reviews as drafts the human acts on; the web app can't merge, approve or write to GitHub. |
| **Where** | In GitHub, set by hand per repo ([getting started](guides/getting-started.md#your-first-instance-and-ticket), [claude-code.md](guides/claude-code.md#working-on-a-repo)). No code in this repo creates or checks them. |
| **Does not stop** | A missing or wrong ruleset: nothing in the platform notices. A bad change the human approves: review is the guard. Principle 8's per-action approval issued by the system (for deploys or production writes) is designed, not built. |

### The human's surfaces

| | |
|---|---|
| **Web app** | No login: whoever reaches it acts as the human. Reach is the boundary. It listens on one configured address and refuses to start on an unspecified address, loopback other than `127.0.0.1`, or the µVM range (`10.200.0.0/16`); it drops connections from that range, and no µVM's traffic reaches it anyway. Every request is checked for its `Host` and `Origin`, every write for a CSRF token; no cookies, no CORS, a strict CSP. It holds no credential and reaches the tools only through narrow viewer sockets: mime's sends only `answer` and `note`, as `human`. What regisseur's gives it includes the instance's configuration (`instance`: roles, allow lists, channels, instructions), which names credentials and holds none. It isn't encrypted itself. `crates/webapp/src/config.rs`, `guard.rs`, `session.rs`, `lib.rs`; [web-app.md](design/web-app.md#security). |
| **Secrets on the host** | Each instance's Claude token (long-lived, from `claude setup-token`; `credentials/<instance>/claude/token`) and the Apps' private keys in `/etc/machinesdancing/credentials`, root only. Credentials the owner installs for an instance (a model server's key), one header line each, in `credentials/<instance>/static/<name>` (root, 0600, written by `scripts/install-credential` over ssh's stdin, never on a command line or in a log); only root's `agent-credentials` reads one, to hand it to barre for a VM whose rules name it, locally or over the pinned `--to` ssh key, and regisseur only asks whether one exists (`--check-static`, a sudoers line per instance) and never reads it. Running µVMs' credentials in `/run/barre/credentials`, readable by barre. barre's authority key in `/etc/barre/ca.key`. each instance's regisseur runs as the same user, `regisseur` (a user per instance comes later), with sudo for an exact list of commands and little sandboxing ([regisseur.md](design/regisseur.md#running-it)). Whoever controls the host has all of it. |

## Trust

| Trusted | Not trusted |
|---|---|
| The host, its kernel, and the tools on it: jete, barre, mime, regisseur, the web app. | Everything inside a µVM: the agent program, the code it runs, the guest kernel. |
| The machine that builds the binaries and the guest image and runs Ansible. | Anything an agent says, about itself or another agent. |
| Configuration in git after the human's review: the instance's roles, barre rules, channels and schemas. | What agents read: issues, web pages, dependencies, files in repos, other agents' messages. |
| GitHub, for the record and for enforcing rulesets. | What agents write: messages, ticket text, pull request titles, names in barre's log. The web app shows them as text. |
| Firecracker and KVM, as upstream ships them. | Skills and investigations until the human has reviewed them. |

The same split is in [architecture.md](architecture.md#trust).

## What doesn't hold

- **Domain fronting.** For names without a credential, barre checks the TLS server name and passes
  the bytes. A client can name an allowed host in the handshake, then ask the same server for
  another site. The risk is limited to sites on the same provider as an allowed name. barre never
  returns the DNS records Encrypted Client Hello needs ([barre.md](design/barre.md#known-limits)).
- **Other ports aren't inspected.** A name allowed on port 22 can carry anything on port 22.
- **Egress limits where, not what.** Anything the agent can read, it can send to a destination it
  is allowed: a branch, a pull request comment, the model API. The µVM holds no secret to leak,
  but it holds the repo and its conversation.
- **Use, not possession.** The agent can't read a credential, but it can use it through barre, as
  far as its scope allows: one repo, one hour at a time for GitHub; the model account for Claude.
  Token budgets count what the harness reports ([regisseur.md](design/regisseur.md#budgets));
  barre logs every request.
- **Injection through content.** Channels decide who can reach an agent, not what it can be told.
  An injection is contained by what doesn't depend on the agent (its egress rules, credentials
  scoped to its repos, and the human's merge), not prevented
  ([architecture.md](architecture.md#open-questions), question 11).
- **Rulesets are manual.** If they are missing, a worker's App can merge. The platform doesn't
  check.
- **One identity per role.** GitHub can't tell which µVM pushed; the commit author says, and the
  agent can change it ([repo-access.md](design/repo-access.md#known-limits)).
- **No login on the web app.** Anyone who reaches its address acts as the human.
- **A long-lived model token on the host.** The µVM never holds it, but the host does.
- **The harness's own checks are off.** Claude Code runs with `--dangerously-skip-permissions`;
  the µVM and barre contain it, not its permission prompts.
- **Not tested end to end:** that IPv6 and ICMP are dropped, that a spoofed source address is
  dropped (both are rules, checked by unit tests), that `jete-agent` refuses a connection from
  inside the guest, and that revoking a policy closes open connections.
- **One `regisseur` user for all of a host's instances.** Where a second instance is added
  ([getting started](guides/getting-started.md#a-second-instance-on-the-host)), both regisseurs run
  as `regisseur`, with one sudoers file, so a bug in one could reach the other's VMs through
  `sudo jete exec`, and use its mime and App lines. What keeps the instances apart is credentials
  and egress per VM, and a mime and a process each; the user is not a boundary. Fine for one
  owner's instances. Another owner needs a host or pool of its own
  ([instances.md](design/instances.md#two-instances-on-one-host)).
- **One host, one human.** The design has one `human` endpoint. More hosts and more humans are
  designed for, not built ([build-order.md](build-order.md#whats-next)).
- **Not hardened, not audited.**

## How the claims were tested

| Claim | Test | Source |
|---|---|---|
| A µVM reaches only what it is given, not the host's SSH, the LAN, the private network or other µVMs | `crates/jete/tests/net.rs`: `a_networked_vm_reaches_only_what_it_is_given`, `vms_never_reach_each_other` | [jete.md, M2](design/jete.md#m2-plan) |
| Behind barre, all TCP and DNS reach barre's port; other UDP doesn't; nothing gets out with nothing listening | `net.rs`: `a_proxied_vm_reaches_only_its_proxy`, `a_proxy_cannot_be_mixed_with_an_allowlist` | [jete.md](design/jete.md#egress-proxy) |
| Names not allowed neither resolve nor connect; a real address needs a rule; a mismatched server name, a name resolving to a private address, another µVM's synthetic address and a reused address are refused, each logged with a reason | `crates/barre/tests/vm.rs`: `a_vm_reaches_what_its_policy_allows_by_name`, `policies_stay_with_their_vm` | [barre.md, G1](design/barre.md#milestones) |
| The µVM holds no secret | G2: a real ticket ran to a pull request with both tokens set by barre. Searching the µVM's files (`/home`, `/root`, `/run`, `/tmp`, `/etc`, `/var`) and every process's environment for either token found only placeholders. `vm.rs`: `barre_sets_credentials_the_vm_never_holds` (header replaced, 421, 502, untrusted without barre's authority) | [barre.md, G2](design/barre.md#milestones) |
| An agent can't push to `main`, change CI, or make its own approval enough | From a µVM with the App's token: a push to `main` was declined, a branch adding a workflow was refused, and after restricting updates the agent's approval left a pull request blocked. The agent trying the merge itself wasn't run. | [repo-access.md](design/repo-access.md#milestone) |
| Undeclared types and recipients, bad bodies and a µVM sending as someone else are refused and recorded | `crates/mime/tests/bus.rs`: `what_isnt_declared_is_refused_with_a_reason`; `crates/mime/tests/vm.rs`: `a_vm_talks_to_the_bus_as_itself`; checked from a µVM on the host | [mime.md, B1](design/mime.md#milestones) |
| The web app refuses a wrong `Host` or `Origin`, and a write without its token; no µVM reaches it | W1: 403 for a wrong `Host` or `Origin`; from a µVM, barre refused the connection ("no rule for this address and port"). W2: a `POST` without the token, or from another origin, refused. `cargo test -p webapp` covers the checks | [web-app.md](design/web-app.md#milestones) |
| On every install, barre allows one name and refuses another | `ansible/smoke.yml`, check 3: a request from a µVM to a name it wasn't given must fail, and barre's log must show a refusal for that µVM and name | [getting started](guides/getting-started.md#smoke-test) |
| A µVM can't escape to the host | Not tested by this project: upstream's design and testing | |

## Reporting a vulnerability

See [SECURITY.md](../SECURITY.md). A way out of this containment is the kind of bug that matters
most here; reports that go beyond the limits above are especially welcome.
