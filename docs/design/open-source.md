# Open to others — design

machinesdancing is Apache-2.0 and public, but today only its author can run it. It builds on a
Mac, deploys over SSH to one host called hemlock, and that host's configuration is committed here.
This stage makes it something a stranger can **read, try, install and contribute to**, on their
own Linux machine, without our hardware or our habits. It comes before the pool's second host
([pool.md](pool.md)) and before several instances ([instances.md](instances.md#several-instances)):
both of those add machines and setups, and each should be added the way a stranger would add it.
Not built.

## Why now

- **People are about to read it.** The project is submitted to a conference. Whoever looks at the
  repo then should find something they can understand and run, not one person's setup.
- **The next steps add machines.** A second host for the pool is "configure another Linux machine".
  If that's done by hand, the way hemlock was, it's done twice. Done through a template and a
  release, the second host is also the first test of the install path.
- **The repo claims to be generic, and isn't quite.** Principle 4 and [instances.md](instances.md)
  keep a team's setup out of this repo, and the instance repo does that for agents. The hosts never
  got the same treatment. `ansible/inventory.yml` names hemlock and the user `carlos`,
  `host_vars/hemlock.yml` holds its network card and VM memory, `group_vars/all.yml` its admin
  user, `ansible/keys/` the author's laptop key. Around 190 lines across docs and scripts say
  hemlock or its address.

## What a stranger needs

| They want to… | Today | After this stage |
|---|---|---|
| Read it | Long design docs, no map | A docs index and a README that shows what it does and how the parts fit, with a picture |
| Check a change builds | Only on a Mac with zig, running tests on hemlock over SSH | CI on every pull request, with no KVM: fmt, clippy, the tests that don't need a VM, the web app's tests and build |
| Try it on a Linux box | Not possible without adapting the Ansible and the scripts | Install a **release** on their own Ubuntu machine with one playbook run, then a smoke test |
| Build from source | Mac → hemlock | On the Linux host itself, natively; the Mac loop stays as one developer option |
| Run agents for their team | Copy the author's instance and guess | Copy the **instance template**, fill in the GitHub Apps and the Claude token |
| Contribute | CONTRIBUTING, a PR | The same, plus issue and PR templates, a code of conduct and a stance on sign-off |

## Three repos for a user

What changed for agents in [instructions.md](instructions.md) applies to hosts too: the tools are
this repo's, and everything about one owner's setup lives in that owner's repos.

| Repo | Holds | Who has one |
|---|---|---|
| **machinesdancing** (this one) | The tools, the Ansible roles, the guest image's recipe, the templates, the releases | Everyone uses the same |
| **A pool repo** (new) | The owner's hosts: inventory, per-host settings (network card, disks, memory budget), admin keys, how the web app is reached, which release to install | One per owner, as [pool.md](pool.md) defines a pool |
| **An instance repo** (as today) | Roles, channels, message types, instructions and skills, budgets, parking | One per team or project, plus its work repo |

The author's own setup becomes a private pool repo (hemlock) and the existing instance repo. This
repo keeps only **templates**, under `templates/pool/` and `templates/instance/`: complete and
working, with placeholders, versioned with the tools, so a template always matches the release it
came with. `scripts/new-pool DIR` and `scripts/new-instance DIR` copy them and say what to fill in.

## Releases

Every binary is already a static musl build with no runtime dependencies, and the web app embeds
its front end. That makes releases simple:

- **A GitHub Actions workflow on a version tag** builds jete, jete-agent, barre, mime, regisseur
  and the web app (with `web/dist` embedded), builds the guest image, and publishes them as a
  GitHub release with a `SHA256SUMS` file. The guest kernel is already a pinned download; the
  release names its version and checksum.
- **Ansible installs a release.** The pool repo says `machinesdancing_version: v0.1.0`; the roles
  download that release's assets, check them against `SHA256SUMS`, and install them. The roles stay
  in this repo; the pool repo's playbook pulls them in at the matching version.
- **Building from source stays.** `machinesdancing_version: source` builds on the host itself
  (rustup, a C toolchain, Node), as an unprivileged user. On Linux, `cargo test` already runs in
  place, so a contributor on a Linux machine with KVM can run every test there. The Mac loop
  (zig, `scripts/hemlock-run`) is kept as a developer option, renamed `host-run`, with the host
  from `MD_HOST` instead of a default name.
- **Versions** are `v0.x.y` while there's no compatibility promise. A release's notes say what
  changed for the pool and the instance (a new key, a removed one), which is what an upgrade needs.

## CI

On every pull request, on GitHub's runners, so contributors get the same answer we do:
`cargo fmt --check`, clippy with `-D warnings`, `cargo test` for everything that doesn't need a VM
(the jete tests that do are already `#[ignore]`d, and stay so), the web app's `npm test`, `tsc` and
build, and `cargo deny` for licenses and advisories. Dependabot keeps cargo, npm and Actions
current. The release workflow reuses the same jobs. Branch protection can then require CI to pass.
That's a stronger check than a worker's own "tests pass", and it doesn't depend on hemlock.

Tests that need KVM keep running on a real host, by hand or through `host-run`. A self-hosted runner
for them is later, and only if needed.

## Reaching the web app

Tailscale is the default, not a requirement. The web app already listens on any address
(`webapp_listen_address`); Tailscale only supplies it when none is set. The pool template asks for
one: a tailnet address, a LAN address, or `127.0.0.1` behind an SSH tunnel. The guide covers all
three. Tailscale stays an optional role for SSH and the web app.

## The getting-started guide

`docs/guides/getting-started.md`, written for someone who has never seen the project:

1. **What you need:** an x86_64 Linux machine with KVM (`/dev/kvm`), Ubuntu Server 26.04 (the one
   tested), a disk or partition for VM images (XFS with reflinks), a machine to run Ansible from,
   a GitHub account for the Apps, and a Claude token.
2. **Pool:** `scripts/new-pool`, fill in the host, run the playbook. The tools are installed from
   a release.
3. **Smoke test:** boot a µVM, run a command in it, see barre refuse a name it wasn't given, see
   mime deliver a message. No GitHub or Claude needed yet.
4. **Instance:** `scripts/new-instance`, create the GitHub Apps with the existing scripts, install
   the Claude token, queue the template's sample ticket, and watch it in the web app.

**Done when** it has been followed from start to end on a clean machine by someone, or something,
that only reads the guide. The pool's second host is the natural first run.

## Tidying for readers

Small, and each easy to review:

- `CODE_OF_CONDUCT.md`, issue forms and a pull request template (which points at PRINCIPLES).
- A sign-off decision in CONTRIBUTING (DCO or none), and how reviews work here (agents write, a
  human reviews and merges).
- `rustfmt.toml` and lint settings committed, `.editorconfig`.
- `docs/README.md`: an index of the guides and designs, and what's built.
- README: a picture of the parts, what works today, a short demo, links to the guide.
- **hemlock in the text:** guides and designs say "the host" and use `hemlock` only as the example
  name. The talks under `docs/talks/` stay as they were given.
- **Personal data:** the author's host, user, key and tailnet addresses leave the repo, into the
  private pool repo. The key is public and the addresses are tailnet-only, so there's no secret
  to purge from history; a check confirms no token or private key was ever committed.

## Milestones

| | Milestone | Done when |
|---|---|---|
| O1 | **Nothing personal in this repo** | `ansible/` has no inventory, host vars, keys or user of anyone's; `templates/pool/` and `templates/instance/` exist; the author's hemlock and instance run from their own pool and instance repos, unchanged; `host-run` takes its host from `MD_HOST`. |
| O2 | **CI** | Every pull request runs the CI jobs, and the main branch requires them. |
| O3 | **Releases** | A tag publishes the binaries, the guest image and `SHA256SUMS`; the pool template installs a release; hemlock is upgraded to one through its pool repo. |
| O4 | **A stranger's path** | The getting-started guide, followed on a clean machine (the pool's second host), ends with an agent's pull request in the web app. |
| O5 | **Tidy** | The reader items above. They can go alongside O1 to O4. |

O1 comes first: CI, releases and the guide all assume a repo that describes no one's machine. O4
then leads into the pool: the second host is installed the stranger's way, and joins the pool
next ([pool.md](pool.md#milestones), P1).

## Not in this stage

- **Other platforms.** x86_64 and Ubuntu Server only; arm64 and other distributions wait for
  someone who needs them.
- **A hosted service** or an installer that doesn't need Ansible.
- **The host as its own build pipeline** (regisseur building and deploying on merge). Elegant and on
  theme, but a newcomer shouldn't need it; later, as dogfooding.
- **Production promises.** The README keeps saying it's an experiment.

## Open questions

1. **Signing releases.** `SHA256SUMS` over HTTPS from GitHub is the floor. Signing (minisign, or
   GitHub's artifact attestations) protects against a compromised release. It costs a key to keep,
   or nothing with attestations. Proposed: attestations.
2. **Sign-off.** DCO (a `Signed-off-by` line, checked in CI) or nothing beyond Apache-2.0's
   inbound=outbound. Agents' commits would need it too.
3. **Where templates live.** Here, under `templates/`, versioned with the tools, as proposed; or
   GitHub template repos, which are easier to start from but drift from the release they match.
4. **The guest image in releases.** It's large (Chromium, Node, Claude Code). A release could ship
   it compressed, or ship only its recipe and build it on the host. Proposed: ship it, as building
   it needs root and takes minutes.
