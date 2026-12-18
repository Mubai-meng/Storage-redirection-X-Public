ensure_log_files() {
  touch "$RUNNING_LOG_FILE" "$STATS_FILE"
  if [ ! -s "$STATS_FILE" ]; then
    echo "0" > "$STATS_FILE"
  fi
  chmod 666 "$RUNNING_LOG_FILE" "$STATS_FILE"
}

now_epoch_seconds() {
  date '+%s' 2>/dev/null || echo 0
}

stop_background_process() {
  target_pid="$1"
  if [ -z "$target_pid" ] || ! kill -0 "$target_pid" 2>/dev/null; then
    return 0
  fi

  children_file="/proc/$target_pid/task/$target_pid/children"
  if [ -r "$children_file" ]; then
    for child_pid in $(cat "$children_file" 2>/dev/null); do
      stop_background_process "$child_pid"
    done
  fi
  kill "$target_pid" 2>/dev/null
  wait "$target_pid" 2>/dev/null
}

stop_collector_by_pid_file() {
  pid_file="$1"
  if [ ! -f "$pid_file" ]; then
    return 0
  fi

  pid=$(cat "$pid_file" 2>/dev/null)
  stop_background_process "$pid"
  rm -f "$pid_file"
}

refresh_uid_map() {
  force_refresh="$1"
  now_sec=$(now_epoch_seconds)
  last_sec=$(cat "$UID_MAP_LAST_REFRESH_FILE" 2>/dev/null)
  last_sec=${last_sec:-0}
  if [ "$force_refresh" != "force" ] && [ -f "$SYSTEM_WRITER_UIDS_FILE" ] && [ -f "$SYSTEM_PACKAGES_FILE" ] && [ $((now_sec - last_sec)) -lt 60 ]; then
    return 0
  fi

  mkdir -p "$CONFIG_DIR"
  tmp_uids_file=$(mktemp "${SYSTEM_WRITER_UIDS_FILE}.tmp.XXXXXX") || return 1

  {
    echo "# package:uid"
    cmd package list packages -U 2>/dev/null |
      sed -n 's/^package:\([^ ]*\).* uid:\([0-9][0-9]*\).*/\1:\2/p' |
      sort -u
  } > "$tmp_uids_file"

  entry_count=$(grep -c '^[^#].*:[0-9][0-9]*$' "$tmp_uids_file" 2>/dev/null)
  if [ "$entry_count" -gt 0 ]; then
    if cmp -s "$tmp_uids_file" "$SYSTEM_WRITER_UIDS_FILE"; then
      rm -f "$tmp_uids_file"
    else
      chmod 644 "$tmp_uids_file" && mv "$tmp_uids_file" "$SYSTEM_WRITER_UIDS_FILE" || return 1
    fi
    echo "$now_sec" > "$UID_MAP_LAST_REFRESH_FILE"
  else
    rm -f "$tmp_uids_file"
  fi

  tmp_packages_file=$(mktemp "${SYSTEM_PACKAGES_FILE}.tmp.XXXXXX") || return 1
  {
    echo "# system packages"
    cmd package list packages -s 2>/dev/null |
      sed -n 's/^package:\(.*\)$/\1/p' |
      sort -u
  } > "$tmp_packages_file"
  package_count=$(grep -c '^[^#]' "$tmp_packages_file" 2>/dev/null)
  if [ "$package_count" -gt 0 ]; then
    if cmp -s "$tmp_packages_file" "$SYSTEM_PACKAGES_FILE"; then
      rm -f "$tmp_packages_file"
    else
      chmod 644 "$tmp_packages_file" && mv "$tmp_packages_file" "$SYSTEM_PACKAGES_FILE" || return 1
    fi
  else
    rm -f "$tmp_packages_file"
  fi
}

sync_shared_config_file() {
  shared_source="$1"
  shared_target="$2"
  if [ ! -f "$shared_source" ]; then
    [ ! -f "$shared_target" ] || rm -f "$shared_target" 2>/dev/null
    return $?
  fi
  cmp -s "$shared_source" "$shared_target" && return 0

  shared_temporary=$(mktemp "$shared_target.tmp.XXXXXX") || return 1
  if cp "$shared_source" "$shared_temporary" 2>/dev/null && \
    chmod 644 "$shared_temporary" 2>/dev/null && \
    chcon u:object_r:shell_data_file:s0 "$shared_temporary" 2>/dev/null && \
    mv "$shared_temporary" "$shared_target" 2>/dev/null; then
    return 0
  fi
  rm -f "$shared_temporary"
  return 1
}

sync_shared_config_dir() {
  shared_config_dir="${SHARED_CONFIG_DIR:-/dev/srx_config}"
  shared_apps_dir="$shared_config_dir/apps"

  mkdir -p "$shared_apps_dir" 2>/dev/null || {
    log -p w -t Boot "shared config sync mkdir failed: $shared_apps_dir"
    return 1
  }
  chmod 755 "$shared_config_dir" "$shared_apps_dir" 2>/dev/null
  chcon u:object_r:shell_data_file:s0 "$shared_config_dir" "$shared_apps_dir" 2>/dev/null
  if [ "${shared_labels_ready:-0}" -eq 0 ]; then
    chcon -R u:object_r:shell_data_file:s0 "$shared_config_dir" 2>/dev/null && shared_labels_ready=1
  fi

  shared_sync_failed=0
  sync_shared_config_file "$CONFIG_DIR/global.json" "$shared_config_dir/global.json" || shared_sync_failed=1
  sync_shared_config_file "$SYSTEM_WRITER_UIDS_FILE" "$shared_config_dir/system_writer_uids.list" || shared_sync_failed=1
  sync_shared_config_file "$SYSTEM_PACKAGES_FILE" "$shared_config_dir/system_packages.list" || shared_sync_failed=1

  for shared_file in "$shared_apps_dir"/*.json; do
    [ -f "$shared_file" ] || continue
    shared_name=${shared_file##*/}
    [ -f "$APPS_CONFIG_DIR/$shared_name" ] || rm -f "$shared_file" 2>/dev/null || shared_sync_failed=1
  done

  if [ -d "$APPS_CONFIG_DIR" ]; then
    for config_file in "$APPS_CONFIG_DIR"/*.json; do
      [ -f "$config_file" ] || continue
      config_name=${config_file##*/}
      sync_shared_config_file "$config_file" "$shared_apps_dir/$config_name" || shared_sync_failed=1
    done
  fi

  return "$shared_sync_failed"
}
