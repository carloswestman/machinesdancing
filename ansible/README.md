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
scripts/test-ansible                       # syntax checks, vm_storage tests, ansible-lint if installed
```

`site.yml` only applies what machinesdancing needs: `network` (VMs' routing and nftables),
`vm_storage`, `firecracker`, `guest_images`, `credentials`. It never upgrades packages;
`upgrade.yml` does that, on demand. Nor does it install jete or barre: `jete.yml` and `barre.yml`
copy a build from the Mac, so they run through `scripts/install-jete` and `scripts/install-barre`,
which build a release first.

The machine itself is applied from your inventory's `host.yml`, which runs the optional roles you
turned on and then this repo's `site.yml`. Runs need `sudo` without a password, or `-K`.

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
| `barre` | Installs barre, the egress gateway, from a release build on the Mac, and runs it as the `barre` service (its own user, no capabilities, systemd sandboxing) on port `barre_port` (15001). Creates `/run/barre/policies` and `/run/barre/credentials` at boot, makes its certificate authority once (`/etc/barre/ca.key` and `ca.crt`, for names with credentials; the guest image trusts `ca.crt`), and installs `barre-vm`, which starts a VM behind barre with a policy and removes both. Applied by `barre.yml`, not `site.yml`. |
| `webapp` | Installs webapp, the web app's server, from a release build on the Mac, and runs it as the `webapp` service (user `webapp`, group `webapp`, which owns the tools' viewer sockets), on the host's tailnet address and `webapp_port` (8080), from `/etc/webapp/config.toml`. Sandboxed: read-only filesystem, a system call filter, `IPAddressDeny=any` and `AF_INET AF_UNIX` only. Applied by `webapp.yml`, not `site.yml`. |
