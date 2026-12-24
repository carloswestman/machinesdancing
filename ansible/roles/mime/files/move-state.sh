#!/bin/sh
# move-state.sh DIR NAME...: moves what is in DIR and isn't one of the NAMEs
# (an instance's directory) into the directory of the first NAME. Prints
# "moved" if it moved anything. Safe to run again.
set -eu
dir=$1
shift
first=$1
[ -d "$dir" ] || exit 0
moved=0
# A host that had no instance ran its mime as `default`: it's the instance's now.
case " $* " in *" default "*) ;; *)
  if [ -d "$dir/default" ] && [ ! -e "$dir/$first" ]; then
    mv "$dir/default" "$dir/$first"
    moved=1
  fi ;;
esac
for e in $(ls -A "$dir"); do
  for n in "$@" default; do
    [ "$e" = "$n" ] && continue 2
  done
  [ -d "$dir/$first" ] || install -d -o mime -g mime -m 0750 "$dir/$first"
  moved=1
  mv "$dir/$e" "$dir/$first/$e"
done
[ "$moved" = 0 ] || echo moved
