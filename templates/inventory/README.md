# My machinesdancing inventory

The hosts machinesdancing installs onto, and the settings that are yours: which hosts, who
logs in, how their storage is made. It is private to you, and lives outside the machinesdancing
checkout. Make it with `scripts/new-inventory DIR` in that checkout.

machinesdancing installs onto a Linux machine you already run, and doesn't manage the machine:
users, keys, hostname, updates, Tailscale and network cards stay yours. This repo has optional
roles for them if you want them (below).

## Set up

1. **Put a machinesdancing checkout next to this directory**, named `machinesdancing`:

   ```
   work/
     machinesdancing/     git clone https://github.com/carloswestman/machinesdancing
     my-inventory/        this directory
   ```

   `ansible.cfg` finds its roles at `../machinesdancing/ansible/roles`, and `host.yml` runs its
   `site.yml`. Check out the release you want to run; this template came from the same one.
2. **Install the Ansible collections**: `ansible-galaxy collection install -r ../machinesdancing/ansible/requirements.yml`.
3. **Fill in `inventory.yml`**: one entry in `vm_hosts` per machine: its address
   (`ansible_host`), the user Ansible logs in as, and `ansible_become_exe: sudo.ws` only if the
   machine has sudo-rs (Ubuntu 26.04). The user must be able to `sudo`.
4. **Fill in `host_vars/<host>.yml`**: copy `host_vars/example.yml`; every variable a host may
   set is there, commented. The one that matters most is VM storage: give a mount point that is
   XFS with reflinks (`vm_storage_mount_existing`), or a volume group (`vm_storage_vg`), or
   leave both out for a file-backed image.
5. **Point machinesdancing's scripts here**, either way:

   ```bash
   export MD_INVENTORY=~/work/my-inventory/inventory.yml
   # or, once:
   mkdir -p ~/.config/machinesdancing && echo ~/work/my-inventory > ~/.config/machinesdancing/inventory
   ```

   (`MD_INVENTORY` is a path to an inventory file or a directory.)
6. **Dry run, then apply**, from this directory:

   ```bash
   ansible-playbook host.yml --check --diff
   ansible-playbook host.yml
   ```

   With `machinesdancing_version` set to a release (`group_vars/all.yml`), this installs it: the
   tools, their services and the guest image (built on the host, which takes minutes the
   first time). With `source`, install the tools with machinesdancing's `scripts/install-*` (or
   `scripts/deploy`).

## Upgrading

Change `machinesdancing_version` to the new release, check out the same tag in `../machinesdancing`
(the guest image's recipe and the roles come from it), read the release's notes for what changed in
settings, and run `ansible-playbook host.yml`. It stops regisseur, replaces the tools, restarts the
services and starts regisseur again; **agents mid-turn have the turn cut short and redone**. It builds
a new guest image for the new version; add `-e guest_image_rebuild=true` to rebuild the image for the
version already installed (after changing `images/` or its settings).

## Optional roles: the machine itself

All are **off**. Turn one on by setting its flag in `group_vars/all.yml` (every host) or
`host_vars/<host>.yml` (one host), and run `host.yml`:

| Flag | Role | Does |
|---|---|---|
| `manage_access` | `access` | Authorizes exactly `admin_ssh_keys` for `admin_user` (removing any other key), turns off password and root login, gives `admin_user` passwordless `sudo` (`access_passwordless_sudo`). Needs `admin_user` and key files in `keys/`. Always dry-run it first: a wrong key list locks you out. |
| `manage_base` | `base` | Hostname from the inventory name, timezone (UTC), base packages, chrony, daily unattended security upgrades (no automatic reboot unless `base_auto_reboot`), journal capped at 2 GB. |
| `manage_tailscale` | `tailscale` | Installs Tailscale and joins the host to your tailnet. The first run needs `TAILSCALE_AUTHKEY` in the environment (a key from the Tailscale admin console: not ephemeral, not reusable). |
| `manage_network_wired` | `network_wired` | Brings up `network_wired_interfaces` with DHCP, preferred over Wi-Fi. |

The roles are plain Ansible roles in `roles/`; edit them freely, they are yours.

## Secrets

Keys and tokens never go in this repo. Public keys (`keys/*.pub`) are fine; pass tokens through
the environment for the run that needs them.
