#!/bin/sh
# Has this Mac back up its home base every day: ~/Papyrus-backups (or the folder given).
#
#   scripts/backup-macos.sh [folder]    start (needs papyrus-cli, see install-macos.sh)
#   scripts/backup-macos.sh --stop      stop; the backups stay
#
# It looks every hour, and makes a backup if there is none from the last 20 hours: a Mac that was
# asleep or away from its home base catches up by itself. If there has been none for three days,
# it says so once a day. Its log is ~/Library/Logs/papyrus-backup.log.
set -eu
label=local.papyrus.backup
plist="$HOME/Library/LaunchAgents/$label.plist"
launchctl bootout "gui/$(id -u)/$label" 2>/dev/null || true
if [ "${1:-}" = --stop ]; then
    rm -f "$plist"
    echo "stopped"
    exit
fi

dest=${1:-"$HOME/Papyrus-backups"}
mkdir -p "$dest"
dest=$(cd "$dest" && pwd)
cli=$(command -v papyrus-cli) || { echo "papyrus-cli is not installed: run scripts/install-macos.sh first" >&2; exit 1; }
case "$dest$cli" in *[\<\>\&]*) echo "$dest: a folder without < > & in its name, please" >&2; exit 1 ;; esac

mkdir -p "$HOME/Library/LaunchAgents" "$HOME/Library/Logs"
cat > "$plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>Label</key><string>$label</string>
<key>ProgramArguments</key><array>
<string>/bin/sh</string><string>-c</string>
<string>"\$1" backup --daily "\$2" || {
  date
  [ -z "\$(find "\$2" -maxdepth 1 -name '2*' -mtime -3)" ] || exit 1
  [ -z "\$(find "\$2" -maxdepth 1 -name .warned -mtime -1)" ] || exit 1
  touch "\$2/.warned"
  osascript -e 'display notification "No backup of the home base for three days. See ~/Library/Logs/papyrus-backup.log" with title "Papyrus"'
  exit 1
}</string>
<string>papyrus-backup</string><string>$cli</string><string>$dest</string>
</array>
<key>StartInterval</key><integer>3600</integer>
<key>RunAtLoad</key><true/>
<key>ProcessType</key><string>Background</string>
<key>StandardOutPath</key><string>$HOME/Library/Logs/papyrus-backup.log</string>
<key>StandardErrorPath</key><string>$HOME/Library/Logs/papyrus-backup.log</string>
</dict></plist>
PLIST
plutil -lint -s "$plist"
launchctl bootstrap "gui/$(id -u)" "$plist"
echo "backing up to $dest every day"
