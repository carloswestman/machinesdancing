# Getting started

From a bare Ubuntu machine to a ticket done by an agent. This guide is for someone who has never
seen the project. Every command is meant to be pasted; `OWNER`, `HOST` and the like are the only
things you replace.

What you'll end up with: a Linux machine that runs agents, each in its own Firecracker µVM behind
an egress gateway that lets it reach only the sites you name; and a web app where you queue a
ticket, watch an agent work on it, and review its pull request. [The README](../../README.md) and
[the architecture](../architecture.md) say what each tool is; you don't need them to follow this.

**The path, in about an hour and a half** (most of it the first build, which runs on its own):

| | You do | You get |
|---|---|---|
| Host | Fill in an inventory: the machine and where VMs are stored. Run one playbook. | The tools installed from a release, and the guest image built. |
| Smoke test | One command. | Four `ok` lines: the host works, before GitHub or Claude are involved. |
| Instance | Make your team's setup from the template; create three GitHub Apps in the browser; copy their keys and a Claude token to the host. | regisseur and the web app running. |
| Ticket | Write one in the web app, and review the pull request it comes back with. | Your first change made by an agent. |

The steps:

1. [Requirements](#requirements)
2. [How we run it](#how-we-run-it)
3. [Install the host](#install-the-host)
4. [Smoke test](#smoke-test)
5. [Reaching the web app](#reaching-the-web-app)
6. [Your first instance and ticket](#your-first-instance-and-ticket)
7. [A second instance on the host](#a-second-instance-on-the-host)
8. [Removing it](#removing-it)
9. [Upgrading and going further](#upgrading-and-going-further)

## Requirements

What we measured on the host the project runs on, with three agents at once:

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

Optional: Tailscale, to reach the web app and SSH from anywhere; a Mac with zig, for the developer
loop that builds there and runs tests on the host ([development.md](development.md)).

**Check virtualization before anything else.** The BIOS must have it on (Intel VT-x, AMD SVM).
On the machine:

```bash
ls /dev/kvm
dmesg | grep -i kvm
```

`/dev/kvm` must exist. If it doesn't, and `dmesg` says KVM is "disabled by BIOS", turn
virtualization on in the BIOS setup (the option is called VT-x, Intel Virtualization Technology,
SVM or AMD-V) and reboot. On a cloud VM, you need one that allows nested virtualization or a
bare-metal instance.

## How we run it

What the project's own host looks like, as one way to do it, not a requirement:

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

The inventory template has optional roles for the first three (`access`, `base`, `tailscale`), all
off. Turn them on for a machine given over to the project; leave them off for one you manage some
other way.

## Install the host

**1. On the control machine** (the one you run Ansible from; Linux or macOS), install Ansible and
`gh`, and sign in to GitHub. On Ubuntu:

```bash
sudo apt install -y ansible git gh
gh auth login
```

On a Mac: `brew install ansible gh git`. Check that you can SSH to the host and `sudo` there:

```bash
ssh HOST sudo true
```

`HOST` is how you reach the machine, as in `ssh`: `user@192.0.2.10`, or a name from your SSH config.
The scripts below read it from `MD_HOST`, so set it once per shell:

```bash
export MD_HOST=HOST
```

**2. Clone machinesdancing at the release,** next to where your inventory will go. The guest image
is built from the checkout's `images/rootfs/`, so the checkout must be the release you install,
not `main`:

```bash
mkdir -p ~/work && cd ~/work
version=$(gh release list -R carloswestman/machinesdancing --limit 1 --json tagName --jq '.[0].tagName')
echo "$version"
git clone --branch "$version" https://github.com/carloswestman/machinesdancing
```

(The first releases are pre-releases such as `v0.1.0-rc.2`; `gh release list` shows the newest
either way. Git warns that you're in a detached HEAD: that's right, it's a tag.)

**3. Make your inventory,** a repo of your own, next to the checkout:

```bash
machinesdancing/scripts/new-inventory my-inventory
cd my-inventory
```

It's yours, and private: it names your hosts. Fill in:

- **`inventory.yml`**: the host. Rename `example`, set `ansible_host` (an address or a DNS name)
  and `ansible_user` (the user that can `sudo`). Ubuntu 26.04 uses sudo-rs, whose password prompt
  Ansible doesn't recognize, so keep `ansible_become_exe: sudo.ws` there; remove it on a machine
  with plain sudo.
- **`host_vars/<host>.yml`**: copy `host_vars/example.yml` to a file named for your host, and set
  VM storage, the one setting that matters. Pick one: `vm_storage_mount_existing: /path` for a
  mount that is already XFS with reflinks; `vm_storage_vg: NAME` for an LVM volume group to make
  a volume in; or neither, for a file-backed XFS image on any disk (slower, but enough to try;
  set `vm_storage_size` to fit the disk, for instance `40g`).
- **`group_vars/all.yml`**: set `machinesdancing_version` to the release you cloned (the value of
  `$version` above). Leave `machinesdancing_components` as it is for now; you'll add two to it in
  [your first instance](#your-first-instance-and-ticket).

Then commit it (`git add . && git commit -m "My inventory"`), and push it to a **private** repo if
you want it kept: `gh repo create my-inventory --private --source . --push`.

**4. Point machinesdancing at it,** so its scripts find the inventory:

```bash
mkdir -p ~/.config/machinesdancing
echo ~/work/my-inventory > ~/.config/machinesdancing/inventory
```

(`MD_INVENTORY=~/work/my-inventory/inventory.yml` in the environment does the same, for one shell.)

**5. Install the Ansible collections and run the playbook,** from the inventory:

```bash
ansible-galaxy collection install -r ../machinesdancing/ansible/requirements.yml
ansible-playbook host.yml --check --diff
ansible-playbook host.yml
```

The first, `--check --diff`, is a dry run: it shows what would change. Some steps can't be shown
before an earlier one has run, so it can't predict everything. The second applies it.

`host.yml` runs the optional roles you turned on (none, so far), then machinesdancing's
`site.yml`. That sets up the VMs' routing and firewall rules, VM storage, Firecracker and the
jailer, and the credentials directory; downloads the release's binaries (jete, barre, mime), checks
them against the release's `SHA256SUMS`, installs them as services (jete's is `jete.service`, which owns the VMs; the `jete` command talks to it on `/run/jete/jete.sock`, for root and the `jete` group, which the SSH user is added to); downloads the guest kernel; and
**builds the guest image on the host, which takes about 40 minutes** the first time (most of it downloading packages from Ubuntu's snapshot service, slower than the archive; `ROOTFS_MIRROR` can point at a local caching proxy of it). The
playbook is safe to run again: it changes only what's different.

**Extra packages in the guest image.** The image has the tools for machinesdancing's own repos
(Rust, Node, Python, a C compiler). An agent can only run the tests its image has the tools for, so
for a project that needs another toolchain, list Ubuntu packages in the host's vars, in your
inventory's `host_vars/<host>.yml`:

```yaml
guest_image_packages: [ruby, ruby-dev, libpq-dev, build-essential]
```

Then rebuild: `ansible-playbook host.yml -e guest_image_rebuild=true`, or `scripts/build-rootfs`,
which reads the list from the inventory (`ROOTFS_PACKAGES="ruby ruby-dev libpq-dev"` in the environment
overrides it). Only Ubuntu's `main` component is in the image, so a package in `universe` (`ruby-full`, `bundler`) is not found: name the `main` ones (`ruby`, `ruby-dev`). Names are checked for form before anything downloads; the packages come from the same pinned
snapshot as the rest, and the image's manifest lists them with their versions. The image is shared
by every instance on the host. Two more things: a large toolchain may need more than the default
12G `ROOTFS_SIZE` (set it through `guest_image_env`, or in the environment for `scripts/build-rootfs`),
and each instance's `allow` must also list the package registry its builds use (`rubygems.org`,
`pypi.org`, …), since the VMs reach the network only through the allow list.

**A pinned Ruby.** Ubuntu's `ruby` is one version (and has no `bundle`), so a repo that pins Ruby
exactly (`.ruby-version`, CI on the same version) can't run on it. Set the version in the host's vars:

```yaml
guest_image_ruby: "3.2.2"    # empty (the default): the image is as before
```

The build (`ROOTFS_RUBY`; `scripts/build-rootfs` reads `guest_image_ruby` from the inventory, as it
does the packages) downloads that release's tarball from `cache.ruby-lang.org`, checks it against the
sha256 in ruby-lang's published index, compiles it in the image into `/opt/ruby/<version>`, and
links `ruby`, `gem`, `bundle`, `rake` … in `/usr/local/bin`, which comes before `/usr/bin` in the
agents' `PATH`. Bundler is the one that Ruby ships, so `bundle install` and `bundle exec` work; the
agent user owns `/opt/ruby/<version>`, so gems install without root. The build adds `make` and the
`-dev` packages for OpenSSL, YAML, zlib and libffi, which native gems need too. The manifest lists
`ruby <version> sha256:…`. Rebuild the image after changing it, as for the packages; the build host
needs to reach `cache.ruby-lang.org`.

## Smoke test

A check that the host works, before any GitHub or Claude is involved. From the machinesdancing
checkout:

```bash
cd ~/work/machinesdancing
scripts/md-ansible smoke.yml
```

`md-ansible` finds your inventory and runs the playbook from `ansible/` against it. It runs on the
host, boots a µVM, runs four checks, removes the VM, and prints one line per check. A healthy
host prints:

```
ok      1. a µVM boots and runs a command (Linux guest 6.18.56+ ... x86_64 GNU/Linux)
ok      2. barre lets through example.com:443 (HTTP 200)
ok      3. barre refuses example.org and logs the refusal
ok      4. mime delivers a message each way
```

What each line means:

1. **A µVM boots and runs a command.** jete started a Firecracker VM from the guest image behind
   barre, and ran `uname` in it. The text in brackets is the guest's answer.
2. **barre lets through a name it was given.** From the VM, a request to the one allowed site
   (`example.com`) got an HTTP answer. This line is what tells a refusal apart from a broken
   network: if it passes, line 3's refusal is barre's doing and not the network being down.
3. **barre refuses a name it wasn't given.** From the VM, a request to `example.org` failed, and
   barre's log records the refusal. barre is what keeps an agent to the sites you name, so this
   line is the point of the system.
4. **mime delivers a message each way.** The VM sent a message that the host read in mime's
   record, and the host sent one that the VM read.

The run ends with every line `ok`. A failing line starts with `FAILED` instead of `ok`, then the
check's name, then what it found, which ends with what to look at, and the playbook fails.

### When a line fails

Read the `FAILED` line first. Then, on the host:

| Failing | Look at |
|---|---|
| 1, the µVM doesn't boot | `ls /dev/kvm` (see [requirements](#requirements)); `sudo systemctl status barre` and `sudo journalctl -u barre -n 50`; `df -h /var/lib/vms` for room on VM storage; that the guest image exists (below). jete is a service: `sudo systemctl status jete` and `sudo journalctl -u jete -n 50` (`jete` says "no jete daemon" when it isn't running). While a VM is still there (`sudo jete ls`), its console log and jete's record of it are in `/var/lib/vms/state/<id>/`. The smoke test removes its VM when it ends. |
| 1, the guest image is missing | The 20-minute build in `host.yml` didn't finish. Run `ansible-playbook host.yml` again from the inventory; add `-e guest_image_rebuild=true` to rebuild it. |
| 2, barre doesn't let the name through | The network is the likelier cause: the host can't reach the site (`ssh "$MD_HOST" curl -sI https://example.com`), or DNS is down. Then `sudo barre ls` and `sudo journalctl -u barre -n 50`. |
| 3, barre doesn't refuse | If 2 passed too, barre is allowing what it shouldn't: `sudo barre ls`, `sudo journalctl -u barre -n 50`, and open an issue. |
| 4, mime doesn't deliver | `sudo systemctl status mime@NAME`, `sudo journalctl -u mime@NAME -n 50` (NAME is your instance's `name`); `sudo mime ls` lists the attached VMs. |
| Any, after an upgrade | `cat /var/lib/machinesdancing/version` on the host is what `host.yml` last installed; it must be the tag your checkout is on (`git -C ~/work/machinesdancing describe --tags`). |

If a VM is left over (the last line says so), remove it with the command that line gives. If it
still fails, [open an issue](https://github.com/carloswestman/machinesdancing/issues) with the
`FAILED` line and the journal's last lines.

## Reaching the web app

The web app is where you watch agents and answer them. It has **no login**: whoever can reach its
address acts as you. So you choose its one address, `webapp_listen_address`, and with it who can
reach it. Set it in `host_vars/<host>.yml` in your inventory. There are three ways:

| Way | `webapp_listen_address` | Who can reach it |
|---|---|---|
| **A tailnet address** (the default) | Leave it out: the role uses the host's `tailscale ip -4`. Needs Tailscale on the host: set `manage_tailscale: true` (see the inventory's README), or install it yourself. | Only machines on your tailnet. Nothing on the LAN or the internet. The recommended way. |
| **An SSH tunnel** | `127.0.0.1`. No Tailscale needed. From your computer run `ssh -L 8080:127.0.0.1:8080 HOST`, then open `http://localhost:8080/`. (`localhost` is allowed as a host name for you.) Keep the same port on both sides of `-L`: the app answers only to its own port, so a different local port gets a 403. If 8080 is taken on your computer, change `webapp_port` instead. | Only people who can SSH to the host. Nothing on the network can reach it: the most closed way. |
| **A LAN address** | The host's address on your network, say `192.168.1.20`. Also set `webapp_client_ranges` to the LAN's range (`["192.168.1.0/24"]`): by default only tailnet addresses (`100.64.0.0/10`) may connect. | Everything on that network. Anyone who can plug in or join the Wi-Fi acts as you: use it only on a network you trust. |


Whatever you pick, `webapp_port` (default 8080) and `webapp_allowed_hosts` (names the app answers
to besides the address, such as the host's MagicDNS name) go in the same file. **Check that the
port is free** on the host first (`ssh "$MD_HOST" sudo ss -ltnp | grep :8080`): if something else
listens there, on that address or on all of them, set `webapp_port` to another. Then open
`http://ADDRESS:8080/` (or your port) in a browser; by a name not in `webapp_allowed_hosts` it
answers 403. [The web app guide](web-app.md#opening-it) covers the rest.

The web app is installed only once you add it to the components, in the next section.

## Your first instance and ticket

The host works; now give it a team to work for. An **instance** is one team's setup: the roles
agents play, what each may reach, and how you want the work done. Its tickets live in a **work
repo**. The agents act on GitHub as **GitHub Apps**, one per role, so that each has only the
access it needs.

You need a GitHub account (or organization) to own all of this. Below, `OWNER` is its name, and
`CODE` is a repo the agents will work on (create a small one, or use an existing one you don't
mind them changing: they open pull requests, they never merge).

**1. Make the instance and the work repo.** From the machinesdancing checkout:

```bash
cd ~/work/machinesdancing
scripts/new-instance ../my-instance --owner OWNER --repo CODE --work my-work --name TEAM
cd ../my-instance
gh repo create OWNER/my-instance --private --source . --push
gh repo create OWNER/my-work --private --add-readme
```

`new-instance` copies the template, fills in your owner, repos and the instance's name, and makes a
git repo of it. `TEAM` names the instance and its GitHub Apps (`TEAM-worker`, `TEAM-lead`,
`TEAM-regisseur`); left out, it's `OWNER`. App names are unique across all of GitHub, so pick one
that's unlikely to be taken. The
instance is private because it decides what an agent may do: change it like code. Edit
`roles/worker.md` and `roles/lead.md` to say how your team works when you're ready; the template's
text works to start. If `CODE` doesn't exist yet, create it:
`gh repo create OWNER/CODE --private --add-readme`.

**2. Create the GitHub Apps,** one per role: the worker, the lead and regisseur (the control
plane). Each opens a GitHub page in your browser: check the App, click **Create**, then it opens
the page to install it. Install each **only on the repos it works on**: the worker and lead on
`CODE`; regisseur on the work repo, the instance repo **and `CODE`**. regisseur reads the worker's
pull request on `CODE` to check it's ready for review: without `CODE`, no ticket ever reaches
review. (If you forget, add it later in GitHub's **Settings → Applications → TEAM-regisseur →
Configure**; regisseur picks the check up again by itself.)

```bash
cd ~/work/machinesdancing
scripts/create-github-app TEAM-worker
scripts/create-github-app TEAM-lead --permissions contents=read,pull_requests=read
scripts/create-github-app TEAM-regisseur --permissions contents=write,pull_requests=write
```

For an organization's repos, add `--org OWNER`. The script needs a browser on the machine you
run it on (the page returns the App's key to it); a machine with no desktop can't. If a name is
taken, pick another and use it in `instance.toml` too.

**3. Put the Apps' keys on the host.** The keys are saved on this machine, under
`~/.config/machinesdancing/github-apps/`; these copy them to the host's credentials directory,
readable by root only:

```bash
scripts/install-github-app TEAM-worker
scripts/install-github-app TEAM-lead
scripts/install-github-app TEAM-regisseur
ssh "$MD_HOST" 'sudo github-token TEAM-worker OWNER/CODE >/dev/null && echo worker ok'
ssh "$MD_HOST" 'sudo github-token --read TEAM-lead OWNER/CODE >/dev/null && echo lead ok'
ssh "$MD_HOST" 'sudo github-token --contents TEAM-regisseur OWNER/my-work OWNER/my-instance >/dev/null && echo regisseur ok'
ssh "$MD_HOST" 'sudo github-token --read TEAM-regisseur OWNER/CODE >/dev/null && echo regisseur on CODE ok'
```

These check that the host can get each App's token on its repos. `--read` and `--contents` ask
for less than the default (write to contents and pull requests), as much as that App was given: a
422, "permissions requested are not granted", means the flag is missing; "isn't installed on"
means the App's install doesn't include that repo.

**4. Give the host the Claude token.** The agents run Claude Code on your Claude subscription (or
an API key; see [claude-code.md](claude-code.md)). With the `claude` CLI installed on this machine:

```bash
mkdir -p ~/.config/machinesdancing
claude setup-token
```

Save the token it prints in `~/.config/machinesdancing/claude-token`, then copy it to the host:

```bash
chmod 600 ~/.config/machinesdancing/claude-token
scripts/install-claude-token --instance TEAM    # TEAM: the `name` in your instance.toml
```

Each instance has its own token, at `/etc/machinesdancing/credentials/TEAM/claude/token`.

**5. Protect the code repo with rulesets,** so that merging and releasing stay yours. Rulesets on
a **private** repo need a paid GitHub plan (Pro, Team or Enterprise); on the free plan they work
only on public repos. Without them, nothing but the worker's instructions keeps it from merging its
own pull request: fine for a throwaway repo you're trying it on, not for code that matters. On
GitHub, in `CODE`'s **Settings → Rules → Rulesets**, as
[claude-code.md](claude-code.md#working-on-a-repo) describes:

- a branch ruleset on `main`: restrict updates (only Repository admin may bypass), and require a
  pull request with a code owner's review, you the only code owner. **Restricting updates is what
  keeps merging yours**: the Apps' permissions would let them approve and merge otherwise
  ([why](../design/repo-access.md#why-restricting-updates-not-only-reviews)).
- a tag ruleset on `v*`: restrict creations, updates and deletions, only Repository admin may
  bypass. A `v*` tag starts a release, so only you can release.

A code owner's review needs a code owner: commit a `.github/CODEOWNERS` file to `CODE` with the
line `* @YOUR-GITHUB-LOGIN`. Without it, that requirement does nothing.

**6. Check the instance and install regisseur and the web app.** In your inventory, add the two
components and the instance's settings, in `group_vars/all.yml` (or the host's file), and the web
app's address from [the section above](#reaching-the-web-app) in `host_vars/<host>.yml`:

```yaml
machinesdancing_components: [jete, barre, mime, regisseur, webapp]
regisseur_instance: https://github.com/OWNER/my-instance
regisseur_github_app: TEAM-regisseur
```

That starts `regisseur@TEAM` (and `mime@TEAM`), with its configuration in `/etc/regisseur/TEAM.toml` and its state
in `/var/lib/regisseur/TEAM`. A host may run another instance beside it: instead of the two variables, list
each in `md_instances` (`- { name: TEAM, repo: https://github.com/OWNER/my-instance, github_app: TEAM-regisseur }`),
and install each one's Claude token with `--instance`. The steps are in
[A second instance on the host](#a-second-instance-on-the-host).

Then run the host playbook again:

```bash
cd ~/work/my-inventory
ansible-playbook host.yml
```

regisseur reads the instance from GitHub as `TEAM-regisseur`, so the instance must be pushed
(step 1) before this. Check that both run:

```bash
ssh "$MD_HOST" systemctl is-active regisseur webapp
```

**7. Queue the sample ticket.** Open the web app at the address you chose, go to **Tickets**,
and use **New ticket**: write a title, a short description with its "Done when", pick the role
`worker`, and queue it. The template's own sample is in
[its README](../../templates/instance/README.md#a-first-ticket) (it asks the agent to add a short "Testing" section to
`CODE`'s README); you can also commit it as `tickets/hello.md` in the work repo.

Within a minute regisseur starts a worker on it: a µVM boots, the agent clones `CODE`, works on a
branch, and opens a pull request. The ticket card moves from **queued** to **in-flight**, and
when the pull request is open, to **review**; the card links to it. Open it on GitHub, read it, and
merge it yourself. Within a minute or two the card moves to **done** and the agent's µVM is
removed. If the agent asks a question, the card says so: answer it in the web app. If
something goes wrong, [regisseur.md](regisseur.md#when-somethings-wrong) says how to read it.

## A second instance on the host

A host can run several instances, each with its own regisseur, mime, GitHub Apps, work repo and
Claude token. Start another when the work needs different trust (another owner, other
credentials), not for another repo of the same owner: that is a `[[repos]]` entry of the instance
you have ([when](../design/instances.md#what-an-instance-is-for)).

**What is shared and what isn't.**

| Shared by the instances | Each instance's own |
|---|---|
| The tools, jete, barre and the web app (one, with an instance picker) | `regisseur@NAME` and `mime@NAME`: process, state, sockets |
| The host's slots: `max_vms` counts the VMs of all of them (`max_agents` still caps each) | The instance repo, the work repo, the three GitHub Apps and their keys |
| The `regisseur` user and its sudo rules | The Claude token, `credentials/NAME/claude/token` |

What keeps them apart is credentials and egress: an agent of one gets no credential of the other,
no barre rule to reach its repos, and can't message its VMs. **What does not:** both regisseurs
run as the one `regisseur` user, so a bug in one could reach the other's VMs through
`sudo jete exec`. That is accepted for two instances of one owner on one host, and it is why an
instance of another owner doesn't belong beside yours ([security-model.md](../security-model.md#what-doesnt-hold)).

**The steps,** in order. `NEW` is the second instance's name; your first one keeps working
throughout.

1. **Make it.** From the machinesdancing checkout, with `MD_INSTANCE` still the first instance's
   (it is how the script knows the host has one) and the inventory at hand:

   ```bash
   scripts/new-instance ../second-instance --owner OWNER --repo CODE --work second-work --name NEW
   ```

   It refuses a name the inventory's `md_instances`, or the first instance, already use, and
   ends by printing the commands below with your names, and the `md_instances` entries. Push the
   repo and create the work repo as it says (`gh repo create ...`).
2. **By hand, in the browser: the Apps.** `scripts/create-github-app NEW-worker`, `NEW-lead` and
   `NEW-regisseur`, with the permissions it prints; each opens GitHub for you to click **Create**
   and install it on its repos only, as in [step 2 above](#your-first-instance-and-ticket).
3. **Their keys,** `scripts/install-github-app NEW-worker` (and `-lead`, `-regisseur`), and the
   `ssh "$MD_HOST" 'sudo github-token ...'` checks of step 3 above.
4. **By hand: the Claude token.** `claude setup-token` (log in as the account this instance should
   use; it may be the same as the first's), save it in `~/.config/machinesdancing/claude-token`,
   then `scripts/install-claude-token --instance NEW`.
5. **Tell the host.** In the inventory, `md_instances` lists every instance, the first included
   (it replaces `regisseur_instance` and `regisseur_github_app`, which you remove):

   ```yaml
   md_instances:
     - { name: FIRST, repo: https://github.com/OWNER/first-instance, github_app: FIRST-regisseur }
     - { name: NEW, repo: https://github.com/OWNER/second-instance, github_app: NEW-regisseur }
   ```

   Then `ansible-playbook host.yml` (or `scripts/deploy --only regisseur --only webapp`; with
   `md_instances` set, `MD_INSTANCE` isn't needed). The first instance's regisseur restarts: turns
   in progress are cut short and redone, as on any restart. The install warns if an instance has
   no Claude token on the host.
6. **Check:** `ssh "$MD_HOST" systemctl is-active regisseur@NEW mime@NEW`, and the web app's
   picker lists both. Queue a ticket in each.

**Try it without touching anything real.** `scripts/new-instance DIR --sample ...` makes the
smallest instance that runs a ticket to review: one role (the worker) and one repo. Point it at
a scratch repo (`gh repo create OWNER/scratch --private --add-readme`) and queue the ticket
"add a line to README". The drill uses exactly that:

```bash
export MD_HOST=host.example.net
scripts/drill-instances --instances FIRST,NEW \
    --sample FIRST=https://github.com/OWNER/scratch-a --sample NEW=https://github.com/OWNER/scratch-b
```

It checks both instances' units, that the host's slots hold across both, that neither sees the
other's tickets, messages or egress, that an agent of one can't message the other's, that each
agent carries its own instance's token, and that restarting one regisseur leaves the other's
agents running. Each check prints `ok` or `FAIL` and why; the exit code is 1 if any failed. The
`--sample` repos need a scratch repo for each, whose instances list it in `[[repos]]` and have
their worker App installed on it; the drill queues a few tickets there and stops them at the end.
It writes nothing else.

**Removing an instance again.** Stop its work first, so nothing is cut mid-turn:
`sudo regisseur stop --instance NEW TICKET` for each ticket, as the web app's Stop does. Then:

1. Take its entry out of `md_instances` and run `ansible-playbook host.yml`. The sudoers lines of
   its Apps go, and the web app no longer lists it. The role doesn't stop what it no longer lists.
2. On the host: `sudo systemctl disable --now regisseur@NEW mime@NEW`, then
   `sudo rm -r /etc/regisseur/NEW.toml /var/lib/regisseur/NEW /var/lib/mime/NEW /etc/machinesdancing/credentials/NEW`.
3. Its Apps' keys: `sudo sh -c 'rm -r /etc/machinesdancing/credentials/NEW-*'`; delete the Apps and
   repos as in [Removing it](#removing-it).

The first instance isn't touched by any of it.

## Removing it

To take a trial setup away again, or one instance:

1. **The Apps:** on GitHub, **Settings → Developer settings → GitHub Apps**, for each App:
   **Advanced → Delete GitHub App**. That uninstalls it from every repo and revokes its key and
   tokens.
2. **The keys:** on the host, `sudo sh -c 'rm -r /etc/machinesdancing/credentials/TEAM-*'` (the
   directory is root's, so the `*` must be expanded as root), and
   `sudo rm -r /etc/machinesdancing/credentials/TEAM` (its Claude token); on this
   machine, `rm -r ~/.config/machinesdancing/github-apps/TEAM-*`.
3. **The repos** you made for it, if they were only for trying: `gh repo delete OWNER/REPO` (it
   asks you to confirm; `gh auth refresh -s delete_repo` first if it says it can't).
4. **The host:** take `regisseur` and `webapp` out of `machinesdancing_components` and run
   `ansible-playbook host.yml`, then on the host `sudo systemctl disable --now regisseur webapp`.

## Upgrading and going further

**Upgrading:** change `machinesdancing_version` in `group_vars/all.yml` to the new release, check
out the same tag in the checkout (the guest image's recipe and the roles come from it), read the
release's notes for what changed in settings, and run `ansible-playbook host.yml` again:

```bash
cd ~/work/machinesdancing
git fetch --tags && git checkout NEWVERSION
cd ~/work/my-inventory
ansible-playbook host.yml
```

It stops regisseur, replaces the tools and starts the services again; **agents mid-turn have the
turn cut short and redone**. It builds a new guest image for the new version.

Going further:

- [The inventory's README](../../templates/inventory/README.md): the optional roles that manage the
  machine itself (SSH keys, upgrades, Tailscale, wired network), Ansible settings, secrets.
- [web-app.md](web-app.md): the web app day to day.
- [regisseur.md](regisseur.md): running regisseur: tickets, budgets, parking, what to do when
  something's wrong.
- [claude-code.md](claude-code.md): running Claude Code in a µVM behind barre, and letting it reach
  more sites.
- [development.md](development.md): building from source and contributing.
- The designs, starting from [the architecture](../architecture.md) and [PRINCIPLES.md](../../PRINCIPLES.md):
  [open-source.md](../design/open-source.md) for how this project is meant to be used by others,
  [instances.md](../design/instances.md) and [pool.md](../design/pool.md) for the setup and the
  pool of hosts.
