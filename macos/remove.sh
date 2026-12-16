[ "$managed" = yes ] || fail 'No managed installation found'
if [ -n "$existing" ]; then
 pkgutil --files "$id" > "$stage/receipt"
 for part in "$manager" "$vendor"; do
   [ "$(cd "$part" && pwd -P)" = "$part" ] || fail 'Unexpected driver path'
   find "$part" -depth -print >> "$stage/files"
 done
 while IFS= read -r f; do
   [ ! -L "$f" ] && [ "$(stat -f %u "$f")" = 0 ] && grep -Fqx "${f#/}" "$stage/receipt" || fail 'Unrecognized driver files; nothing removed'
 done < "$stage/files"
fi
stop_jobs
if [ -n "$existing" ]; then
 systemextensionsctl list > "$stage/extensions"
 if grep -F "$id" "$stage/extensions" | grep -F 'activated enabled' >/dev/null; then
   "$manager/Contents/MacOS/Karabiner-VirtualHIDDevice-Manager" deactivate
 fi
 systemextensionsctl list > "$stage/extensions"
 if grep -F "$id" "$stage/extensions" | grep -v 'waiting to uninstall on reboot' >/dev/null; then fail 'Approve driver removal in System Settings and retry'; fi
 while IFS= read -r f; do
   if [ -d "$f" ]; then rmdir "$f"; else rm -f "$f"; fi
 done < "$stage/files"
 pkgutil --forget "$id"
fi
for l in $labels; do rm -f "$jobs/$l.plist"; done
rm -f "$root/approved.kbd" "$root/approved.sha256" "$root/engine.log" "$root/control.sock" "$root/kg-control" "$root/kanata" "$root/driver" "$root/owner"
rmdir "$root"
