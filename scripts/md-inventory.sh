# Sourced by the scripts that run Ansible: sets and exports MD_INVENTORY, the
# owner's inventory (a file or a directory, kept outside this repo). It is
# MD_INVENTORY if set, else the path in ~/.config/machinesdancing/inventory.
# With neither, the script stops and says how to set one.

if [[ -z ${MD_INVENTORY:-} && -f ~/.config/machinesdancing/inventory ]]; then
  MD_INVENTORY=$(sed -e 's/[[:space:]]*$//' -e "s|^~|$HOME|" ~/.config/machinesdancing/inventory)
fi
if [[ -z ${MD_INVENTORY:-} ]]; then
  echo "${0##*/}: no inventory. Set MD_INVENTORY to your inventory (a file or a directory), or" >&2
  echo "  write its path in ~/.config/machinesdancing/inventory. To make one: scripts/new-inventory DIR" >&2
  exit 1
fi
if [[ ! -e $MD_INVENTORY ]]; then
  echo "${0##*/}: the inventory $MD_INVENTORY does not exist" >&2
  exit 1
fi
export MD_INVENTORY

# The instance too, if there is one: MD_INSTANCE, or else the path in
# ~/.config/machinesdancing/instance. Ansible reads its name from it when the
# inventory has no md_instances (it names mime@NAME, so a host with mime needs
# one or the other). Not required here.
if [[ -z ${MD_INSTANCE:-} && -f ~/.config/machinesdancing/instance ]]; then
  MD_INSTANCE=$(sed -e 's/[[:space:]]*$//' -e "s|^~|$HOME|" ~/.config/machinesdancing/instance)
fi
export MD_INSTANCE=${MD_INSTANCE:-}
