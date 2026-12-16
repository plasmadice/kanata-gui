install -m 755 "$engine" "$stage/kanata"
install -m 755 "$control" "$stage/kg-control"
install -m 600 "$pkg" "$stage/driver.pkg"
verify "$stage/kanata" "$ehash"
verify "$stage/kg-control" "$chash"
verify "$stage/driver.pkg" "$dhash"
pkgutil --check-signature "$stage/driver.pkg" | grep -F 'Developer ID Installer:' | grep -F '(G43BCU2T37)' >/dev/null
spctl -a -t install "$stage/driver.pkg"
if [ -n "$phash" ]; then
 [ "$(plutil -extract ProgramArguments.5 raw -o - "$stage/dev.kanata-gui.engine.plist")" = "$root/approved.kbd" ] || fail 'Command profile must be protected'
 [ -f "$profile" ] && [ ! -L "$profile" ] || fail 'Review the command profile again'
 install -m 600 "$profile" "$stage/approved.kbd"
 verify "$stage/approved.kbd" "$phash"
 printf %s "$phash" > "$stage/approved.sha256"
fi
stop_jobs
if [ "$managed" = no ]; then mkdir -m 755 "$root"; printf %s "$owner" > "$root/owner"; fi
prepare_log
if [ "$existing" != "$version" ]; then installer -pkg "$stage/driver.pkg" -target /; fi
printf %s "$version" > "$root/driver"
[ "$(pkgutil --pkg-info "$id" | awk '/^version:/{print $2}')" = "$version" ] || fail 'Driver receipt mismatch'
check_vendor
# Switch to a protected job before installing a command-capable executable.
# On the way back install Standard before restoring a writable profile path.
install_jobs(){
 for l in $labels; do install -o root -g wheel -m 644 "$stage/$l.plist" "$jobs/$l.plist"; done
}
if [ -n "$phash" ]; then
 for name in approved.kbd approved.sha256; do [ ! -L "$root/$name" ] || fail 'Unexpected profile symlink'; done
 install -o root -g wheel -m 600 "$stage/approved.kbd" "$root/approved.kbd"
 verify "$root/approved.kbd" "$phash"
 install -o root -g wheel -m 644 "$stage/approved.sha256" "$root/approved.sha256"
 install_jobs
fi
for item in kanata kg-control; do
 [ ! -L "$root/$item" ] || fail 'Unexpected symlink'
 install -o root -g wheel -m 755 "$stage/$item" "$root/$item"
done
verify "$root/kanata" "$ehash"; verify "$root/kg-control" "$chash"
if [ -z "$phash" ]; then
 install_jobs
 rm -f "$root/approved.kbd" "$root/approved.sha256"
fi
for l in dev.kanata-gui.engine dev.kanata-gui.vhid dev.kanata-gui.activate dev.kanata-gui.control; do
 launchctl bootstrap system "$jobs/$l.plist"
 loaded "$l" || fail "Job not loaded: $l"
done