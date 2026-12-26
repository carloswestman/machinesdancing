# ansible

Installs machinesdancing's software and configuration on the hosts that run VMs: Firecracker, VM
storage, guest images, the VMs' routing, credentials' directories, and the components.

## Your machine, your inventory

machinesdancing installs onto a Linux machine you already run, beside what is there, and does not
manage the machine. Who may log in, hostname, updates, Tailscale and the network cards are yours;
there are optional roles for them in the inventory template (`templates/inventory/roles`), off by
default.

Nothing about your hosts lives in this repo. The **inventory** is yours, kept outside it, with
group `vm_hosts`. Make one with `scripts/new-inventory DIR`, which copies
[`templates/inventory`](../templates/inventory) (read its README) and says what to fill in.

Point everything at it, either way:

```bash
export MD_INVENTORY=~/work/my-inventory/inventory.yml    # a file or a directory
# or, once:
echo ~/work/my-inventory > ~/.config/machinesdancing/inventory
```

The scripts (`scripts/install-*`, `scripts/deploy`, `scripts/md-ansible`) use `MD_INVENTORY`, else
that file. Run directly, `ansible-playbook` needs `MD_INVENTORY` itself (`ansible.cfg` reads it).
With none, every playbook stops at `preflight.yml` and says how to set one.

## What a host needs

A Linux machine (Ubuntu Server LTS, x86_64, with KVM: `/dev/kvm`), an SSH login that can `sudo`,
and a place for VM storage (below). Put it in `vm_hosts` in your inventory.

## Running

Through `scripts/md-ansible`, which finds your inventory and runs from `ansible/`:

```bash
ansible-galaxy collection install -r ansible/requirements.yml   # once
scripts/md-ansible site.yml --check --diff    # dry run: show what would change
scripts/md-ansible site.yml                   # apply
scripts/md-ansible upgrade.yml                # upgrade all packages, report if a reboot is needed
scripts/install-jete                       # build jete on the Mac, install it (jete.yml)
scripts/install-barre                      # build barre on the Mac, install and run it (barre.yml)
scripts/install-github-app SLUG            # copy a GitHub App's key to the host, after site.yml
scripts/md-ansible smoke.yml               # check the host: a VM boots, barre allows and refuses, mime delivers
scripts/test-ansible                       # syntax checks, vm_storage tests, ansible-lint if installed
```

`site.yml` only applies what machinesdancing needs: `network` (VMs' routing and nftables),
`vm_storage`, `firecracker`, `guest_images`, `credentials`. It never upgrades packages;
`upgrade.yml` does that, on demand. With `machinesdancing_version: source` it doesn't install jete or barre: `jete.yml` and `barre.yml`
copy a build from the Mac, so they run through `scripts/install-jete` and `scripts/install-barre`,
which build a release first.

The machine itself is applied from your inventory's `host.yml`, which runs the optional roles you
turned on and then this repo's `site.yml`. Runs need `sudo` without a password, or `-K`.

## Installing and upgrading a release

`machinesdancing_version` in the inventory's `group_vars` says what the host runs:

| Value | Does |
|---|---|
| `vX.Y.Z` (`v0.1.0-rc.1`) | `site.yml` downloads that release's `jete`, `barre`, `mime`, `regisseur` and `webapp` (`machinesdancing_components` picks fewer), checks each against the release's `SHA256SUMS`, installs them where the source path does, and starts the services. Nothing is built or copied from your machine. |
| `source` (default) | As before: `site.yml` leaves the tools alone; `scripts/install-*` and `scripts/deploy` build on the Mac and install through the same roles. |

Every role that installs a binary takes it from the `release_asset` role, which downloads and checks
it in release mode and uses the build in `target/` in source mode. A release's assets are cached on
the host, in `/var/cache/machinesdancing/releases/<version>`.

**Upgrading** is changing `machinesdancing_version` (and checking out the same tag beside the
inventory) and running the host playbook. regisseur is stopped before mime is replaced and started
after, as `scripts/deploy` does, so an old regisseur never talks to a new mime. Agents mid-turn have the
turn cut short; regisseur redoes it. The version a host runs is in `/var/lib/machinesdancing/version`. A release install also removes `scripts/deploy`'s record (`deployed`), and `scripts/deploy` writes `source` to `version`, so going back to `source` with `scripts/deploy --all` installs everything.

**The guest image** is never released: `guest_images` builds it on the host, from `images/rootfs/` in
the checkout the roles come from, with the release's `jete-agent` and `mime` (the built ones for
`source`), trusting the host's barre CA. It builds when there is no image for the version yet, or with
`-e guest_image_rebuild=true`. Its manifest lists the sha256 of `jete-agent` and `mime`. `scripts/build-rootfs`
still builds it from the Mac.

`scripts/test-ansible` checks that `release_asset` picks the release or the build (`tests/release_asset.yml`)
and runs `--syntax-check` on the roles in both modes.

## Smoke test

`scripts/md-ansible smoke.yml` tells you the host works, before any GitHub or Claude setup. It needs
only what `host.yml` installs (`jete`, `barre`, `mime`) and no instance. On each host in `vm_hosts`, in
order, it checks that:

1. a µVM boots behind barre (`barre-vm run example.com:443`) and runs `uname -a` (`jete exec`);
2. barre lets through what it was given: `curl https://example.com` from the VM gets an HTTP answer;
3. barre refuses what it wasn't given: `curl https://example.org` fails, and barre's log (the journal)
   has a refusal for that VM and name, so a broken network doesn't pass for a working filter;
4. mime delivers: the VM sends a `progress` message and the host reads it in `mime log`, then the host
   sends one and the VM reads it with `mime inbox`. The playbook attaches the VM with the smallest
   configuration (role `worker`, one channel each way, the type `progress`).

It prints one line per check, `ok` or what failed and what to look at, and fails if any failed. It
always removes the VM (`barre-vm rm`), also when a check fails; `jete ls` shows none left. With barre
stopped, the VM boots without it (check 1 passes), check 2 fails and says to look at barre.

## VM storage

Per-VM disks are instant copies, so VM storage must be XFS with reflinks, mounted at
`/var/lib/vms`. `vm_storage` takes one of three, the first that is set (in the host's
`host_vars`), and checks reflinks in every case:

| Set | Does |
|---|---|
| `vm_storage_mount_existing` | A mount point that is already XFS with reflinks: checked and left as it is. If it is not `/var/lib/vms`, it is bind-mounted there. |
| `vm_storage_vg` | Creates a logical volume `vm_storage_lv` of `vm_storage_size` in that volume group, formats it XFS with reflinks, mounts it at `/var/lib/vms`. |
| neither | A sparse image file `vm_storage_file` of `vm_storage_size`, formatted XFS with reflinks, mounted through a loop device at `/var/lib/vms` (in fstab, so it returns after a reboot). Slower; enough to try. |

`scripts/test-ansible` checks which way each input takes (`tests/vm_storage.yml`).

## Environment variables

Secrets never live in this repo or your inventory. Pass them through the environment for the run
that needs them.

| Variable | Used by | Needed when |
|---|---|---|
| `MD_INVENTORY` | the scripts, `ansible.cfg` | Always, unless `~/.config/machinesdancing/inventory` names it. |
| `TAILSCALE_AUTHKEY` | the optional `tailscale` role | Only the first run on a host that is not on the tailnet yet. Later runs ignore it. See the template's README. |

## Roles

The optional roles `access`, `base`, `tailscale` and `network_wired` are in `templates/inventory/roles`.

| Role | Does |
|---|---|
| `network` | Turns on IPv4 forwarding for VMs' networks, and installs nftables with its boot-time service kept off. The host's wired ports are the owner's: the optional `network_wired` role in the inventory template. |
| `vm_storage` | XFS with reflinks mounted at `/var/lib/vms`, from a given mount point, a new logical volume or a file-backed image (see VM storage). Fails if reflinks are unavailable. |
| `firecracker` | Requires KVM, installs the pinned Firecracker release (checksum-verified) under `/opt/firecracker/<version>`, links `firecracker` and `jailer` into `/usr/local/bin`, creates `/var/lib/vms/images` and `/var/lib/vms/jailer`. |
| `guest_images` | Installs the pinned guest kernel (checksum-verified) as `/var/lib/vms/images/kernels/vmlinux`, installs `mmdebstrap` for building root filesystems, creates `/var/lib/vms/images/rootfs`. |
| `jete` | Installs the `jete` CLI from a release build on the Mac as `/usr/local/bin/jete`. Applied by `jete.yml`, not `site.yml`. |
| `barre` | Installs barre, the egress gateway, from a release build on the Mac, and runs it as the `barre` service (its own user, no capabilities, systemd sandboxing) on port `barre_port` (15001). Creates `/run/barre/policies` and `/run/barre/credentials` at boot, keeps its record of every line it logs in `/var/lib/barre/record` (a file per day, `barre_record_days` days, 90 by default), makes its certificate authority once (`/etc/barre/ca.key` and `ca.crt`, for names with credentials; the guest image trusts `ca.crt`), and installs `barre-vm`, which starts a VM behind barre with a policy and removes both. Applied by `barre.yml`, not `site.yml`. |
| `webapp` | Installs webapp, the web app's server, from a release build on the Mac, and runs it as the `webapp` service (user `webapp`, group `webapp`, which owns the tools' viewer sockets), on the host's tailnet address and `webapp_port` (8080), from `/etc/webapp/config.toml`. Sandboxed: read-only filesystem, a system call filter, `IPAddressDeny=any` and `AF_INET AF_UNIX` only: with a second host it reads that host's barre through a socket (below), and runs no ssh. Applied by `webapp.yml`, not `site.yml`. |

## A second host (a pool)

List both hosts in `vm_hosts` (see `templates/inventory/inventory-two-hosts.yml`, with `host-a` and `host-b`)
and name the home host with `md_home_host`. With one host, nothing changes. The `pool` role then, on the
first run: makes regisseur's and root's SSH keys on the home host and each instance's relay key on the other
host; takes the other host's SSH host key **from the host itself, over Ansible's own connection** (not
`ssh-keyscan` at run time, and no trust on first use) into `/etc/machinesdancing/ssh/known_hosts`; and puts
each public key where its other end accepts it (the `regisseur` and `agent-credentials` users on the other
host, with `restrict` and, for credentials, a forced `barre credential-serve`; the `webapp` key, handed to the home host's `barre-remote` user, for the web app's forwarders; the relay's key in
`mime-relay`'s `authorized_keys` on the home host). The other host gets the same sudoers file as the home
host, jete, barre, the relay and the guest image, and no regisseur, mime service or web app. Each host must
reach the other by the name in `md_ssh_host` (default `ansible_host`). Run `site.yml` for both hosts in one
play, so the keys one host makes are there for the other.

The web app reads the other host's barre through a socket, `/run/barre-remote/HOST.sock`, one
`barre-remote-HOST.socket` unit per remote host (none with one host). Each connection runs an `ssh` as the
`barre-remote` user, which holds the key (the web app holds none). **Names are resolved when connecting**
(by that ssh, and by regisseur's), from `md_ssh_host`: no address is stored anywhere, so a host whose address
changes needs nothing redone. After a deploy, `systemctl status barre-remote-HOST.socket` says it is
listening; a failing ssh shows in `journalctl -u 'barre-remote-HOST@*'`. Design: `docs/design/pool.md`.

If your hosts' sshd restricts who may log in (`AllowUsers`, `AllowGroups`), it has to admit `regisseur` and
`agent-credentials` on each remote host and `mime-relay` on the home host. The pool role adds a drop-in on
each remote host (`ClientAliveInterval 5`, `ClientAliveCountMax 3` for `regisseur`) so a dead link ends the
session there; regisseur ends a cut turn itself before redoing it.
