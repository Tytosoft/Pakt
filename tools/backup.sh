#!/bin/sh
# Daily backup for Pakt. Runs in the image pakt-backup (postgres:18 with age
# and rclone, tools/Dockerfile.backup) next to the database.
#
#   - backs up at BACKUP_TIME (default 02:30, time zone TZ) with pg_dump in custom format and
#     checks every backup with pg_restore --list
#   - encrypts it with age for the public key BACKUP_AGE_RECIPIENT (age1...) into
#     BACKUP_DIR (default /backups) as pakt-<time>.dump.age. The private key for
#     decrypting is NOT on the server but with the administrator (tools/backup-key.sh).
#     The master key (/data/secret.key) lies next to it, likewise encrypted (secret.key.age)
#   - without BACKUP_AGE_RECIPIENT unencrypted as before (Pakt then warns in the health check)
#   - optionally copies every new backup to a second target: BACKUP_COPY_DIR (mounted
#     folder, e.g. a share) and/or BACKUP_RCLONE_REMOTE (e.g. s3:bucket/pakt, credentials via
#     RCLONE_CONFIG_* variables)
#   - deletes backups older than BACKUP_KEEP_DAYS (default 14) days, also on the second target
#   - tests the restore once a week: the fresh backup (still unencrypted, only
#     in the protected work folder) is restored with restore-db.sh check into pakt_restore_check
#     (as in a real restore, with owners and rights), counted and deleted
#   - writes the status to BACKUP_DIR/status.json; Pakt shows it under Administration → Operations
#
# Connection: PGHOST and the values from db.env (POSTGRES_USER, POSTGRES_PASSWORD, POSTGRES_DB).
# BACKUP_RUN_NOW=1 backs up (and tests) immediately on start. BACKUP_ONCE=1 backs up once with a test and exits.
set -u
umask 077

DIR="${BACKUP_DIR:-/backups}"
TIME="${BACKUP_TIME:-02:30}"
KEEP="${BACKUP_KEEP_DAYS:-14}"
RECIPIENT="${BACKUP_AGE_RECIPIENT:-}"
COPY_DIR="${BACKUP_COPY_DIR:-}"
REMOTE="${BACKUP_RCLONE_REMOTE:-}"
export PGUSER="${PGUSER:-${POSTGRES_USER:-postgres}}"
export PGPASSWORD="${PGPASSWORD:-${POSTGRES_PASSWORD:-}}"
export PGDATABASE="${PGDATABASE:-${POSTGRES_DB:-pakt}}"
STATE="$DIR/.state"
WORK="$STATE/work.dump"
mkdir -p "$STATE"
# The service (own user, mounted read-only) reads status.json and the file names; the
# backups themselves stay 600 (and encrypted), the work folder with the open dump 700.
chmod 755 "$DIR" 2>/dev/null || true
chmod 700 "$STATE" 2>/dev/null || true

get() { cat "$STATE/$1" 2>/dev/null || printf '%s' "${2:-}"; }
put() { printf '%s' "$2" > "$STATE/$1"; }
# For JSON: defuse quotation marks, backslashes and line breaks.
esc() { printf '%s' "$1" | tr '\n\r\t' '   ' | sed 's/\\/\\\\/g; s/"/\\"/g' | cut -c1-400; }

copy_target() {
    t=""
    [ -n "$COPY_DIR" ] && t="Ordner $COPY_DIR"
    [ -n "$REMOTE" ] && t="${t:+$t, }rclone $REMOTE"
    printf '%s' "$t"
}

write_status() {
    tmp="$DIR/status.json.part"
    encrypted=false
    [ -n "$RECIPIENT" ] && encrypted=true
    printf '{"last_ok_epoch":%s,"last_file":"%s","last_size":%s,"last_error":"%s","last_error_epoch":%s,"restore_ok_epoch":%s,"restore_error":"%s","encrypted":%s,"copy_target":"%s","copy_ok_epoch":%s,"copy_error":"%s"}\n' \
        "$(get last_ok_epoch 0)" "$(esc "$(get last_file)")" "$(get last_size 0)" "$(esc "$(get last_error)")" \
        "$(get last_error_epoch 0)" "$(get restore_ok_epoch 0)" "$(esc "$(get restore_error)")" \
        "$encrypted" "$(esc "$(copy_target)")" "$(get copy_ok_epoch 0)" "$(esc "$(get copy_error)")" > "$tmp"
    chmod 644 "$tmp"
    mv "$tmp" "$DIR/status.json"
}

fail() {
    put last_error "$1"; put last_error_epoch "$(date +%s)"; write_status
    echo "Backup failed: $1" >&2
}

wait_for_db() {
    for _ in $(seq 1 60); do
        pg_isready -q && break
        sleep 2
    done
    pg_isready -q || return 1
    # On first installation the container starts together with Pakt: only back up once the
    # migrations have created the schema (otherwise the first backup would be empty).
    for _ in $(seq 1 150); do
        [ "$(psql -tAc "SELECT to_regclass('public.persons') IS NOT NULL" 2>/dev/null)" = "t" ] && return 0
        sleep 2
    done
    return 1
}

# Step 1: dump into the protected work folder, checked.
dump() {
    rm -f "$WORK"
    if [ -n "$RECIPIENT" ] && ! command -v age > /dev/null 2>&1; then
        fail "BACKUP_AGE_RECIPIENT ist set, aber age fehlt im Image (tools/Dockerfile.backup verwenden)"
        return 1
    fi
    if ! wait_for_db; then
        fail "Datenbank nicht erreichbar oder noch ohne Schema (startet Pakt?)"
        return 1
    fi
    if pg_dump -Fc -f "$WORK" 2> "$STATE/stderr" && pg_restore --list "$WORK" > /dev/null 2>> "$STATE/stderr"; then
        return 0
    fi
    rm -f "$WORK"
    fail "$(tail -n 3 "$STATE/stderr")"
    return 1
}

restore_test() {
    [ -f "$WORK" ] || return 0
    # Same way as in a real restore (restore-db.sh), only into a database of its own
    # that is deleted afterwards: with owners and rights, in one transaction.
    if result=$(sh /restore-db.sh check "$WORK" 2> "$STATE/stderr"); then
        put restore_ok_epoch "$(date +%s)"; put restore_error ""
        echo "Restore test: ${result#Restored: }"
    else
        put restore_error "Wiederherstellung failed: $(tail -n 2 "$STATE/stderr")"
        echo "Restore test failed: $(get restore_error)" >&2
        write_status
        return 1
    fi
    write_status
}

# Step 2: encrypted (or open as before) into the backup folder, key next to it.
store() {
    stamp=$(date +%Y-%m-%d-%H%M)
    if [ -n "$RECIPIENT" ]; then
        file="$DIR/pakt-$stamp.dump.age"
        if ! age -r "$RECIPIENT" -o "$file.part" "$WORK" 2> "$STATE/stderr"; then
            rm -f "$file.part" "$WORK"
            fail "Verschlüsseln failed: $(tail -n 2 "$STATE/stderr")"
            return 1
        fi
        mv "$file.part" "$file"
        # Only re-encrypt the master key if it has changed; never store it openly.
        if [ -r /data/secret.key ]; then
            sum=$(sha256sum /data/secret.key | cut -d' ' -f1)
            if [ "$sum" != "$(get key_sum)" ] || [ ! -f "$DIR/secret.key.age" ]; then
                age -r "$RECIPIENT" -o "$DIR/secret.key.age.part" /data/secret.key && mv "$DIR/secret.key.age.part" "$DIR/secret.key.age" && put key_sum "$sum"
            fi
        fi
        rm -f "$DIR/secret.key"
        # Encrypt older, still unencrypted backups (from before encryption was switched on) retroactively.
        for old in "$DIR"/pakt-*.dump; do
            [ -f "$old" ] || continue
            if age -r "$RECIPIENT" -o "$old.age.part" "$old" 2>> "$STATE/stderr"; then
                mv "$old.age.part" "$old.age" && touch -r "$old" "$old.age" && rm -f "$old"
                echo "Encrypted retroactively: $(basename "$old")"
            fi
        done
    else
        file="$DIR/pakt-$stamp.dump"
        if ! mv "$WORK" "$file" 2> "$STATE/stderr"; then
            rm -f "$WORK"
            fail "Ablegen failed: $(tail -n 2 "$STATE/stderr")"
            return 1
        fi
        if [ -r /data/secret.key ] && ! cmp -s /data/secret.key "$DIR/secret.key" 2>/dev/null; then
            cp /data/secret.key "$DIR/secret.key"
        fi
    fi
    rm -f "$WORK"
    chmod 600 "$file"
    put last_ok_epoch "$(date +%s)"; put last_file "$(basename "$file")"; put last_size "$(wc -c < "$file" | tr -d ' ')"
    find "$DIR" -maxdepth 1 \( -name 'pakt-*.dump' -o -name 'pakt-*.dump.age' \) -mtime "+$KEEP" -delete
    echo "Backup: $(basename "$file") ($(get last_size) bytes, $( [ -n "$RECIPIENT" ] && echo encrypted || echo UNENCRYPTED))"
    write_status
    copy_offsite "$file"
}

# Step 3: copy to a second target.
copy_offsite() {
    file="$1"
    [ -n "$COPY_DIR$REMOTE" ] || return 0
    key="$DIR/secret.key.age"
    [ -f "$key" ] || key="$DIR/secret.key"
    err=""
    if [ -n "$COPY_DIR" ]; then
        if mkdir -p "$COPY_DIR" && cp "$file" "$COPY_DIR/" && { [ ! -f "$key" ] || cp "$key" "$COPY_DIR/"; }; then
            find "$COPY_DIR" -maxdepth 1 \( -name 'pakt-*.dump' -o -name 'pakt-*.dump.age' \) -mtime "+$KEEP" -delete
        else
            err="Ordner $COPY_DIR nicht beschreibbar"
        fi
    fi
    if [ -n "$REMOTE" ]; then
        if ! command -v rclone > /dev/null 2>&1; then
            err="${err:+$err; }rclone fehlt im Image"
        elif rclone copy "$file" "$REMOTE" 2> "$STATE/stderr" && { [ ! -f "$key" ] || rclone copy "$key" "$REMOTE" 2>> "$STATE/stderr"; }; then
            rclone delete "$REMOTE" --min-age "${KEEP}d" --include 'pakt-*' 2>> "$STATE/stderr" || true
        else
            err="${err:+$err; }rclone: $(tail -n 1 "$STATE/stderr")"
        fi
    fi
    if [ -z "$err" ]; then
        put copy_ok_epoch "$(date +%s)"; put copy_error ""
        echo "Copy: $(copy_target)"
    else
        put copy_error "$err"
        echo "Copy failed: $err" >&2
    fi
    write_status
}

# Returns non-zero if the dump, the restore test or storing the backup failed. The scheduler loop
# ignores the status (it keeps running and reports via status.json); BACKUP_ONCE=1 passes it on as
# the exit code, so deploy/update.sh aborts instead of migrating without a fresh, tested backup.
# A failed copy to the second target is only reported: the local backup exists.
run() {
    dump || return 1
    rc=0
    # Test the restore once a week (or if it has never run or last failed).
    last=$(get restore_ok_epoch 0)
    if [ "${1:-}" = "test" ] || [ $(( $(date +%s) - last )) -ge $(( 6 * 86400 )) ] || [ -n "$(get restore_error)" ]; then
        restore_test || rc=1
    fi
    store || return 1
    return "$rc"
}

if [ -n "$RECIPIENT" ]; then
    echo "Backup: daily at $TIME to $DIR, encrypted with age, retention $KEEP days${COPY_DIR:+, copy to $COPY_DIR}${REMOTE:+, copy to $REMOTE}"
else
    echo "Backup: daily at $TIME to $DIR, UNENCRYPTED (BACKUP_AGE_RECIPIENT missing), retention $KEEP days"
fi
if [ "${BACKUP_ONCE:-0}" = "1" ]; then
    run test || exit 1
    exit 0
fi
# On first start (no status yet) back up right away so that the health check does not warn until night.
if [ "${BACKUP_RUN_NOW:-0}" = "1" ] || [ ! -f "$DIR/status.json" ]; then
    run || true
fi
while true; do
    now=$(date +%s)
    next=$(date -d "today $TIME" +%s)
    [ "$next" -gt "$now" ] || next=$(date -d "tomorrow $TIME" +%s)
    sleep $(( next - now ))
    run || true
done
