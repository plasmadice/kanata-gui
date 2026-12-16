[ "$managed" = yes ] || fail 'No managed installation'
label=dev.kanata-gui.engine
plist="$jobs/$label.plist"
safe "$root/kanata"; safe "$plist"
[ "$(plutil -extract ProgramArguments.0 raw -o - "$plist")" = "$root/kanata" ] || fail 'Unexpected engine'
[ "$(plutil -extract ProgramArguments.4 raw -o - "$plist")" = "$(plutil -extract ProgramArguments.5 raw -o - "$stage/$label.plist")" ] || fail 'Unexpected runtime profile'
if pgrep -x kanata >/dev/null; then fail 'Pause Kanata before enabling error capture'; fi
prepare_log
cp "$plist" "$stage/old.plist"
if loaded "$label"; then launchctl bootout "system/$label"; fi
if ! install -o root -g wheel -m 644 "$stage/$label.plist" "$plist" || ! launchctl bootstrap system "$plist"; then
  install -o root -g wheel -m 644 "$stage/old.plist" "$plist"
  launchctl bootstrap system "$plist"
  fail 'Restored previous engine job after setup error'
fi
loaded "$label" || fail 'Engine job not loaded'
