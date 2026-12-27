# Keep the existing helper, launchd arguments and approved profile unchanged.
[ "$managed" = yes ] && [ "$existing" = "$oldversion" ] || fail 'Managed driver changed. Refresh Kanata Components.'
verify "$root/kanata" "$oldhash"
if [ -n "$phash" ]; then
 [ "$(plutil -extract ProgramArguments.5 raw -o - "$jobs/dev.kanata-gui.engine.plist")" = "$root/approved.kbd" ] || fail 'Review the protected command profile in Kanata Components.'
 verify "$root/approved.kbd" "$phash"
 safe "$root/approved.sha256"
 [ "$(cat "$root/approved.sha256")" = "$phash" ] || fail 'Approve the changed profile in Kanata Components first.'
fi
install -o root -g wheel -m 755 "$engine" "$stage/kanata"
verify "$stage/kanata" "$ehash"
prepare_package(){
 install -m 600 "$1" "$2"
 verify "$2" "$3"
 pkgutil --check-signature "$2" | grep -F 'Developer ID Installer:' | grep -F '(G43BCU2T37)' >/dev/null
 spctl -a -t install "$2"
}
if [ "$existing" != "$version" ]; then
 prepare_package "$pkg" "$stage/driver.pkg" "$dhash"
 prepare_package "$oldpkg" "$stage/previous.pkg" "$oldhash_driver"
fi
active_jobs=''
for l in $labels; do if loaded "$l"; then active_jobs="$active_jobs $l"; fi; done
restore_jobs(){
 for l in $active_jobs; do
  if ! loaded "$l"; then launchctl bootstrap system "$jobs/$l.plist"; fi
  loaded "$l" || fail "Could not reload $l"
 done
}
set_driver(){
 installer -pkg "$1" -target /
 [ "$(pkgutil --pkg-info "$id" | awk '/^version:/{print $2}')" = "$2" ] || fail 'Driver receipt mismatch'
 check_vendor
 printf %s "$2" > "$stage/driver"
 mv -f "$stage/driver" "$root/driver"
}
# A hard link both preserves the original inode and requires same-volume rename.
ln "$root/kanata" "$stage/previous"
verify "$stage/previous" "$oldhash"
driver_started=no
rollback(){
 trap - EXIT
 printf 'Update failed. If recovery fails, keep %s and check Kanata Components before resuming.\n' "$stage" >&2
 if [ ! -e "$stage/kanata" ]; then mv -f "$stage/previous" "$root/kanata"; fi
 verify "$root/kanata" "$oldhash"
 if [ "$driver_started" = yes ]; then
  stop_jobs
  set_driver "$stage/previous.pkg" "$existing"
 fi
 restore_jobs
 rm -rf "$stage"
 exit 1
}
trap rollback EXIT
stop_jobs
if pgrep -x kanata >/dev/null; then fail 'Kanata is still running. Pause and retry.'; fi
mv -f "$stage/kanata" "$root/kanata"
verify "$root/kanata" "$ehash"
if [ "$existing" != "$version" ]; then
 driver_started=yes
 set_driver "$stage/driver.pkg" "$version"
fi
restore_jobs
trap 'rm -rf "$stage"' EXIT
