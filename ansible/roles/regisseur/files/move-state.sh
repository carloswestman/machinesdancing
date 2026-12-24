#!/bin/sh
# move-state.sh old|token STATE CONFIG CREDS NAME...: moves the old regisseur.service's
# files to the first NAME's places: everything in STATE (/var/lib/regisseur)
# that isn't an instance's directory goes into STATE/NAME, CONFIG
# (/etc/regisseur) config.toml becomes NAME.toml, and CREDS
# (/etc/machinesdancing/credentials) claude/token becomes NAME/claude/token.
# Each is moved only if it's there and its new place isn't. Prints "moved" if
# it moved anything. Safe to run again.
#
# The first argument, `old` or `token`: `old` (the old unit was there) moves
# all three, `token` only the token.
set -eu
what=$1
state=$2
config=$3
creds=$4
shift 4
first=$1
moved=0
if [ "$what" = old ]; then
  if [ -d "$state" ]; then
    [ -d "$state/$first" ] || install -d -o regisseur -g regisseur -m 0700 "$state/$first"
    for e in "$state"/* "$state"/.[!.]*; do
      [ -e "$e" ] || continue
      n=${e##*/}
      case " $* " in *" $n "*) continue ;; esac
      if [ -e "$state/$first/$n" ]; then
        echo "move-state: $e and $state/$first/$n both exist" >&2
        exit 1
      fi
      mv "$e" "$state/$first/$n"
      moved=1
    done
  fi
  if [ -f "$config/config.toml" ]; then
    if [ -e "$config/$first.toml" ]; then
      echo "move-state: $config/config.toml and $config/$first.toml both exist" >&2
      exit 1
    fi
    mv "$config/config.toml" "$config/$first.toml"
    moved=1
  fi
fi
if [ -f "$creds/claude/token" ]; then
  if [ -e "$creds/$first/claude/token" ]; then
    echo "move-state: $creds/claude/token and $creds/$first/claude/token both exist" >&2
    exit 1
  fi
  install -d -m 0700 "$creds/$first" "$creds/$first/claude"
  mv "$creds/claude/token" "$creds/$first/claude/token"
  rmdir "$creds/claude" 2>/dev/null || true
  moved=1
fi
[ "$moved" = 0 ] || echo moved
