set -eu
export PATH=/usr/bin:/bin:/usr/sbin:/sbin
umask 077
root=/Library/KanataGUI
jobs=/Library/LaunchDaemons
id=org.pqrs.Karabiner-DriverKit-VirtualHIDDevice
manager=/Applications/.Karabiner-VirtualHIDDevice-Manager.app
vendor='/Library/Application Support/org.pqrs/Karabiner-DriverKit-VirtualHIDDevice'
labels='dev.kanata-gui.control dev.kanata-gui.engine dev.kanata-gui.activate dev.kanata-gui.vhid'
fail(){ printf '%s\n' "$1" >&2; exit 1; }
safe(){
 [ ! -L "$1" ] && [ "$(stat -f %u "$1")" = 0 ] && [ $((0$(stat -f %Lp "$1") & 022)) = 0 ] || fail "Unsafe installation path: $1"
}
verify(){
 safe "$1"
 [ "$(shasum -a 256 "$1" | cut -d ' ' -f 1)" = "$2" ] || fail 'Staging checksum mismatch'
}
loaded(){ launchctl print "system/$1" >/dev/null 2>&1; }
prepare_log(){
  file="$root/engine.log"
  [ ! -L "$file" ] || fail 'Unexpected log symlink'
  if [ -e "$file" ]; then
    safe "$file"; [ -f "$file" ] && [ "$(stat -f %l "$file")" = 1 ] || fail 'Unexpected log file'
  else
    touch "$file"
  fi
  chmod -N "$file"; chmod 600 "$file"
  chmod +a "user:$(id -nu "$owner") allow read" "$file"
}
stop_jobs(){
 for l in $labels; do
   if loaded "$l"; then launchctl bootout "system/$l"; fi
   if loaded "$l"; then fail "Could not unload $l"; fi
 done
}
check_vendor(){
 for app in "$manager" "$vendor/Applications/Karabiner-VirtualHIDDevice-Daemon.app"; do
  [ ! -L "$app" ] || fail 'Unexpected driver symlink'
  codesign --verify --deep --strict '-R=anchor apple generic and certificate leaf[subject.OU] = "G43BCU2T37"' "$app"
 done
}
safe /Library; safe "$jobs"
[ ! -L "$root" ] || fail 'Unexpected symlink'
managed=no
if [ -e "$root" ]; then
 safe "$root"; safe "$root/owner"
 [ "$(cat "$root/owner")" = "$owner" ] || fail 'Installed for another account'
 managed=yes
fi
for l in $labels; do
 p="$jobs/$l.plist"
 [ ! -L "$p" ] || fail 'Unexpected launchd symlink'
 if [ -e "$p" ] || loaded "$l"; then
   [ "$managed" = yes ] || fail "Unmanaged launchd job: $l"
   safe "$p"; [ "$(plutil -extract Label raw -o - "$p")" = "$l" ] || fail 'Unexpected launchd job'
 fi
done
for p in /Applications/Karabiner-Elements.app "$jobs"/org.pqrs.* "$jobs"/com.kanata.*; do
 [ ! -e "$p" ] || fail 'Another Kanata or Karabiner installation was found. Not changing shared components.'
done
for l in homebrew.mxcl.kanata sh.brew.kanata; do if loaded "$l"; then fail 'Another Kanata job is loaded'; fi; done
existing=$(pkgutil --pkg-info "$id" 2>/dev/null | awk '/^version:/{print $2}')
if [ -n "$existing" ] || [ -e "$vendor" ] || [ -e "$manager" ]; then
 [ "$managed" = yes ] && [ -n "$existing" ] || fail 'Driver already installed outside Kanata GUI'
 safe "$root/driver"; [ "$(cat "$root/driver")" = "$existing" ] || fail 'Driver ownership changed'
 check_vendor
fi
if pgrep -x kanata >/dev/null; then
 active=$(launchctl print system/dev.kanata-gui.engine | awk '/^[[:space:]]*pid = /{print $3;exit}')
 [ -n "$active" ] && [ "$(pgrep -x kanata)" = "$active" ] || fail 'Another Kanata process is running'
fi
stage=$(mktemp -d /private/var/root/kg.XXXXXXXX)
trap 'rm -rf "$stage"' EXIT
