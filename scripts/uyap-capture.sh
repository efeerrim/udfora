#!/usr/bin/env bash
# Linux lab only. Use synthetic files with the Turkish v5.4.20 UI at 1280x1600.
set -euo pipefail
umask 077
if [[ $# != 3 || ! -f $1 || -e $2 || ! $3 =~ ^[1-9][0-9]{0,2}$ ]]; then
    echo 'Usage: UYAP_HOME=/path/to/UYAPEditor JAVA=/path/to/java scripts/uyap-capture.sh synthetic.udf NEW_DIRECTORY PAGE_COUNT' >&2
    exit 2
fi
: "${UYAP_HOME:?Supply the local official editor directory}"
export JAVA="${JAVA:-java}"
export UYAP_HOME
export PAGES="$3"
mkdir -m 700 "$2"
cp -- "$1" "$2/sample.udf"
cd "$2"
export HOME="$PWD/home"
mkdir "$HOME"
unset DISPLAY XAUTHORITY DBUS_SESSION_BUS_ADDRESS SSH_AUTH_SOCK XDG_RUNTIME_DIR WAYLAND_DISPLAY
xvfb-run -a -s '-screen 0 1280x1600x24' bwrap --die-with-parent --unshare-net --unshare-pid \
    --ro-bind / / --bind "$PWD" "$PWD" --dev /dev --proc /proc --tmpfs /run bash -eu <<'LAB'
cp="$UYAP_HOME/."
for jar in "$UYAP_HOME"/*.jar; do cp="$cp:$jar"; done
start=$(date +%s%3N)
: > editor.err
"$JAVA" -Xmx200m -Djava.io.tmpdir="$HOME" -Duser.home="$HOME" -cp "$cp" tr.com.havelsan.uyap.system.editor.common.WPAppManager getNewWPInstance EDITOR_TYPE_DOCUMENT "$PWD/sample.udf" > editor.log 2> editor.err &
pid=$!
trap 'kill "$pid" 2>/dev/null || true; wait "$pid" || true' EXIT
for i in {1..120}; do
    kill -0 "$pid"
    if grep -q "OutOfMemoryError" editor.err; then echo "UYAP exhausted its heap" >&2; exit 1; fi
    if xdotool search --onlyvisible --name 'sample.udf' > window; then
        echo "$(( $(date +%s%3N) - start ))" > title-ms
        break
    fi
    sleep 1
done
test -s title-ms
sleep 5
if xdotool search --onlyvisible --name 'Son S' >/dev/null; then
    # Close the version notes without choosing the persistent "don't show" option.
    xdotool mousemove 725 1030 click 1
    sleep 1
fi
xdotool windowsize "$(head -1 window)" 1000 1550
sleep 1
xdotool mousemove 560 440
for ((i=1; i<=PAGES; i++)); do
    kill -0 "$pid"
    if ((i>1)); then
        xdotool click --repeat 3 --delay 35 5
        sleep 1
    fi
    scrot "$(printf 'screen-%03d.png' "$i")"
    if grep -qE 'Exception|Error:|\[Fatal Error\]' editor.err; then exit 1; fi
done
LAB
