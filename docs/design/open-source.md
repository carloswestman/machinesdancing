# Open to others — design

machinesdancing is Apache-2.0 and public, but today only its author can run it. It builds on a
Mac, deploys over SSH to one host called hemlock (the example name below), and that host's configuration is committed here.
This stage makes it something a stranger can **read, try, install and contribute to**, on their
own Linux machine, without our hardware or our habits. It comes before the pool's second host
([pool.md](pool.md)) and before several instances ([instances.md](instances.md#several-instances)):
both of those add machines and setups, and each should be added the way a stranger would add it.
Partly built: the instance template and `scripts/new-instance` exist (`templates/instance/`); the inventory template and the rest do not.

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
| Try it on a Linux box | Not possible without adapting the Ansible and the scripts | Install a **release** on their own Ubuntu machine with one playbook run, then a smoke test |
| Build from source | Mac → hemlock | On the Linux host itself, natively; the Mac loop stays as one developer option |
| Run agents for their team | Copy the author's instance and guess | Copy the **instance template**, fill in the GitHub Apps and the Claude token |

## Where machinesdancing stops

Today `ansible/site.yml` takes a fresh Ubuntu Server and manages the whole machine: who may log in
and with which keys (removing any other), passwordless sudo, the hostname, unattended upgrades,
the network cards, an LVM volume it formats, the tailnet. That's right for a machine given over to
it, and wrong to ask of a stranger: they'd need a box just for trying the project.

So machinesdancing **installs onto a Linux machine you already run, beside what's there**, and
doesn't manage the machine. A host that also serves something else, like the pool's
[shared hosts](pool.md#decisions), is the normal case.

| Stays in machinesdancing (running it) | Moves to your inventory repo (your machine) |
|---|---|
| Firecracker and the jailer, the guest kernel and image, the VMs' routing and firewall rules, VM storage, credentials' directories, jete, barre, mime, regisseur, the web app | Admin users and SSH keys (`access`), hostname, timezone, upgrades (`base`), Tailscale, the network cards (`network`'s wired interfaces) |

**VM storage** needs XFS with reflinks, for instant per-VM copies. Today the role creates an LVM
volume on `ubuntu-vg` and formats it. It will take one of three, in this order of preference: a
mount point you give that's already XFS with reflinks; an LVM volume group to make one in (today's
way); or, with neither, a file-backed XFS image on any disk, slower but enough to try.

The roles move out as they are, into the inventory template as optional roles (see
[the getting-started guide](../guides/getting-started.md)).

## Three repos for a user

What changed for agents in [instructions.md](instructions.md) applies to hosts too: the tools are
this repo's, and everything about one owner's setup lives in that owner's repos.

| Repo | Holds | Who has one |
|---|---|---|
| **machinesdancing** (this one) | The tools, the Ansible roles, the guest image's recipe, the templates, the releases | Everyone uses the same |
| **An inventory repo** (new) | The owner's hosts: inventory, per-host settings (network card, disks, memory budget), admin keys, how the web app is reached, which release to install | One per owner, as [pool.md](pool.md) defines a pool |
| **An instance repo** (as today) | Roles, channels, message types, instructions and skills, budgets, parking | One per team or project, plus its work repo |

An owner's inventory repo takes machinesdancing's roles at a released version (`ansible-galaxy` requirements pointing at a tag), so upgrading is changing one line. This
repo keeps only **templates**, under `templates/inventory/` and `templates/instance/`: complete and
working, with placeholders, versioned with the tools, so a template always matches the release it
came with. `scripts/new-inventory DIR` and `scripts/new-instance DIR` copy them into new repos and say what to
fill in.

Templates in this repo, not one combined repo, because the parts can't share one: this repo is
public and the same for everyone, an inventory repo holds keys and host names, and regisseur reads
an instance from its own repo, which decides who may change an agent's rules. Templates here are
also the best example a reader can browse, and they're versioned with the release they match.
GitHub template repos would add a "Use this template" button, but drift from the release; a
script does the same from the right version.

## Releases

Every binary is already a static musl build with no runtime dependencies, and the web app embeds
its front end. That makes releases simple:

- **A GitHub Actions workflow on a version tag** builds jete, jete-agent, barre, mime, regisseur
  and the web app (with `web/dist` embedded), and publishes them as a
  GitHub release with a `SHA256SUMS` file. The guest kernel is already a pinned download; the
  release names its version and checksum.
- **Ansible installs a release.** The inventory repo says `machinesdancing_version: v0.1.0`; the roles
  download that release's assets, check them against `SHA256SUMS`, and install them. The roles stay
  in this repo; the inventory repo's playbook pulls them in at the matching version.
- **Building from source stays.** `machinesdancing_version: source` builds on the host itself
  (rustup, a C toolchain, Node), as an unprivileged user. On Linux, `cargo test` already runs in
  place, so a contributor on a Linux machine with KVM can run every test there. The Mac loop
  (zig, `scripts/host-run`, then named `hemlock-run`) is kept as a developer option, renamed `host-run`, with the host
  from `MD_HOST` instead of a default name.
- **Versions** are `v0.x.y` while there's no compatibility promise. A release's notes say what
  changed for the pool and the instance (a new key, a removed one), which is what an upgrade needs.

## Building the releases

The release workflow runs on GitHub's runners, so building no longer depends on one machine or a Mac.
It runs the tests that don't need a VM before it publishes (the jete tests that do are already
`#[ignore]`d). Running the same jobs on every pull request is a small step from there, listed
under [Later](#later).

## Reaching the web app

Tailscale is the default, not a requirement. The web app already listens on any address
(`webapp_listen_address`); Tailscale only supplies it when none is set. The pool template asks for
one: a tailnet address, a LAN address, or `127.0.0.1` behind an SSH tunnel. The guide covers all
three. Tailscale stays an optional role for SSH and the web app.

## The getting-started guide

`docs/guides/getting-started.md`, written for someone who has never seen the project. It opens
with two short sections, and the README's "What you need" becomes a summary that links to them.

**Requirements**, with what we measured on the host the project runs on (three agents at once):

| | Required | Notes |
|---|---|---|
| CPU | x86_64 with hardware virtualization, `/dev/kvm` present | arm64 isn't supported. A 6-core desktop CPU runs three agents. |
| OS | Ubuntu Server 26.04 | The one tested. Others may work; the roles assume `apt` and systemd. |
| Memory | 3 GiB per agent at once, plus what the host's own services use | About 3.5 GiB for the host's services: 16 GB runs three agents. Parked agents take none. |
| Disk | XFS with reflinks for VM storage: an existing mount, a volume group to make one in, or a file | A guest image takes about 2 GB on disk (a 12 GiB sparse file); each agent's disk grows with its builds. 40 GB to try, 80 GB to work. Each build keeps the old image: after one, `jete images prune` leaves the current image, two to roll back to, and any a VM was made from (`--keep N`, the `guest_images_keep` setting). |
| Access | `sudo` on the machine, SSH to it from where you run Ansible | |
| Network | Outbound HTTPS to GitHub and Anthropic, and to package registries for agents' builds | Nothing needs to be reachable from the internet. |
| Accounts | A GitHub account or organization for the Apps (one per role), a Claude subscription or API key | Not needed for the smoke test. |
| Control machine | Ansible 2.x, from Linux or macOS | |

Optional: Tailscale, to reach the web app and SSH from anywhere; a Mac with zig, for the
developer loop that builds there and runs tests on the host.

**How we run it.** What the project's own host looks like, as one way to do it, not a requirement:

- **A machine given over to agents,** or shared with a memory budget for them. It's managed
  entirely from a private inventory repo: nothing is changed on it by hand, so it can be rebuilt
  from scratch.
- **Its access is narrow:** key-only SSH for one admin user, whose keys are the only ones allowed;
  passwordless sudo for that user; unattended security upgrades; a capped journal.
- **On a tailnet:** SSH and the web app listen only on the tailnet address. Nothing is exposed to
  the internet or the LAN.
- **VM storage on its own LVM volume,** formatted XFS with reflinks.
- **Each team's setup in a private instance repo,** and its tickets in a work repo next to it. One
  GitHub App per role, installed only on the repos that role works on. Branch protection: only a
  human merges. A tag ruleset on `v*`: only a human releases.
- **Parking on** for workers, so waiting agents give back their memory.
- **After every merge, `scripts/deploy`;** after a change to the image, a rebuild.

The roles that do the first three (`access`, `base`, `tailscale`) move out of `ansible/`, as
above, and ship with the inventory template as **optional** roles. An owner turns them on for a
machine that's given over to the project, and leaves them off for one that's managed some other way.

The steps then follow:

1. **Inventory:** `scripts/new-inventory`, fill in the host, run the playbook. The tools are installed from
   a release.
2. **Smoke test:** boot a µVM, run a command in it, see barre refuse a name it wasn't given, see
   mime deliver a message. No GitHub or Claude needed yet.
3. **Instance:** `scripts/new-instance`, create the GitHub Apps with the existing scripts, install
   the Claude token, queue the template's sample ticket, and watch it in the web app.

**Done when** it has been followed from start to end on a clean machine by someone, or something,
that only reads the guide. The pool's second host is the natural first run.

## Milestones

Three, in this order: binaries, configuration templates, and a script to try it.

| | Milestone | Done when |
|---|---|---|
| O1 | **Nothing personal, and templates** | `ansible/` has no inventory, host vars, keys or user of anyone's; guides and designs say "the host" (hemlock is only the example name; the talks stay as given); `templates/inventory/` and `templates/instance/` exist; the author's hemlock and instance run from their own pool and instance repos, unchanged; `host-run` takes its host from `MD_HOST`. |
| O2 | **Releases** | A version tag publishes the binaries and `SHA256SUMS`; the pool template installs a release; an existing host is upgraded to one through its inventory repo. |
| O3 | **Try it** | `scripts/new-inventory`, one playbook run and a smoke test (boot a µVM, see barre refuse a name, see mime deliver a message), then `scripts/new-instance` and a sample ticket, with the getting-started guide. Followed on a clean machine by someone who only reads the guide: the pool's second host is that run. |

O3 then leads into the pool: the second host is installed the stranger's way, and joins the pool
next ([pool.md](pool.md#milestones), P1).

## Later

Useful for contributors and readers, but not needed to try the project:

- **CI on every pull request:** the release workflow's jobs (fmt, clippy, the tests without KVM, the
  web app's tests and build), `cargo deny` and Dependabot, required by branch protection.
- **Tidying:** a code of conduct, issue and PR templates, a sign-off stance in CONTRIBUTING, lint
  settings committed, a docs index, a README picture and demo.

## Not in this stage

- **Other platforms.** x86_64 and Ubuntu Server only; arm64 and other distributions wait for
  someone who needs them.
- **A hosted service** or an installer that doesn't need Ansible.
- **The host as its own build pipeline** (regisseur building and deploying on merge). Elegant and on
  theme, but a newcomer shouldn't need it; later, as dogfooding.
- **Production promises.** The README keeps saying it's an experiment.

## Decisions

1. **Signing:** GitHub's artifact attestations. One step in the release workflow, no key to keep;
   anyone checks a download with `gh attestation verify FILE --repo OWNER/machinesdancing`, which
   proves it was built by this repo's workflow from a given commit. `SHA256SUMS` stays for a quick
   check.
2. **Templates:** in this repo, copied into separate repos by a script (above).
3. **Guest images are built on each host, never released.** An image is the owner's, not part of
   the product: it trusts that host's barre certificate authority, it includes software we may not
   redistribute (Claude Code, chrome-headless-shell), and an owner may want more than one image
   (a toolchain per kind of work). The recipe (`images/rootfs/`) is in this repo; installing a host
   builds its image there, with the release's `jete-agent` and `mime`, in about ten minutes.
