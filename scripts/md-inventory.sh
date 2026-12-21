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
