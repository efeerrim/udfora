#!/bin/sh
# Installed by "udfora menu install".
# Nautilus and Caja can expand %F inside the names passed in argv.
# Use the original local selection. URI counts disambiguate embedded newlines.
paths=${CAJA_SCRIPT_SELECTED_FILE_PATHS:-${NAUTILUS_SCRIPT_SELECTED_FILE_PATHS:-}}
uris=${CAJA_SCRIPT_SELECTED_URIS:-${NAUTILUS_SCRIPT_SELECTED_URIS:-}}
unset CAJA_SCRIPT_SELECTED_FILE_PATHS CAJA_SCRIPT_SELECTED_URIS
unset NAUTILUS_SCRIPT_SELECTED_FILE_PATHS NAUTILUS_SCRIPT_SELECTED_URIS
invalid_selection() {
    case ${LANG:-} in
        tr*) message='Yerel dosya seçimi okunamadı. Belgeleri Udfora penceresine sürükleyin.' ;;
        *) message='Could not read the local selection. Drop the documents into Udfora instead.' ;;
    esac
    timeout 4 notify-send -- Udfora "$message" 2>/dev/null ||
        timeout 18 /usr/bin/zenity --info --no-markup --title=Udfora --timeout=15 --text="$message" 2>/dev/null ||
        printf '%s\n' "$message" >&2
    exit 2
}
if [ -n "$uris" ] || [ -n "$paths" ]; then
    count=0
    while IFS= read -r uri; do
        case $uri in
            '') continue ;;
            *%0[Aa]*) invalid_selection ;;
            file:///*) count=$((count+1)) ;;
            *) invalid_selection ;;
        esac
    done <<EOF
$uris
EOF
    set --
    while IFS= read -r file; do
        case $file in
            '') continue ;;
            /*) set -- "$@" "$file" ;;
            *) invalid_selection ;;
        esac
    done <<EOF
$paths
EOF
    [ "$count" -gt 0 ] && [ "$#" -eq "$count" ] || invalid_selection
fi
