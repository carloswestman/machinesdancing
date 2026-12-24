#!/bin/sh
# move-state.sh DIR NAME...: moves the old mime.service's state into the
# directory of the first NAME. That layout is known: `record` and `inbox` at the
# top of DIR. Only those move, and only while DIR/record exists: a directory this
# didn't make is never moved. A host that had no instance ran its mime as
# `default`: its directory becomes the first NAME's, if that isn't there yet.
# Prints "moved" if it moved anything. Safe to run again.
set -eu
dir=$1
shift
first=$1
[ -d "$dir" ] || exit 0
moved=0
case " $* " in *" default "*) ;; *)
  if [ -d "$dir/default" ] && [ ! -e "$dir/$first" ]; then
    mv "$dir/default" "$dir/$first"
    moved=1
  fi ;;
esac
if [ -d "$dir/record" ]; then
  [ -d "$dir/$first" ] || install -d -o mime -g mime -m 0750 "$dir/$first"
  for e in record inbox; do
    if [ -e "$dir/$e" ]; then
      if [ -e "$dir/$first/$e" ]; then
        echo "move-state: $dir/$e and $dir/$first/$e both exist" >&2
        exit 1
      fi
      mv "$dir/$e" "$dir/$first/$e"
    fi
  done
  moved=1
fi
[ "$moved" = 0 ] || echo moved
