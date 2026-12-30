#!/bin/sh
set -eu
umask 077

fail() {
    printf 'Minik: %s\n' "$*" >&2
    exit 1
}

case "$(uname -s)" in
    Darwin)
        platform=macOS
        cache="${HOME:?}/Library/Caches/minik"
        display=cocoa
        install='brew install qemu'
        ;;
    Linux)
        platform=Linux
        cache="${XDG_CACHE_HOME:-${HOME:?}/.cache}/minik"
        display=gtk
        install='Install QEMU with your package manager, e.g. sudo apt install qemu-system-x86 qemu-system-gui'
        [ -n "${DISPLAY:-}${WAYLAND_DISPLAY:-}" ] ||
            fail 'Run this command from a graphical desktop session.'
        ;;
    *) fail 'This launcher supports macOS and Linux.' ;;
esac

command -v qemu-system-x86_64 >/dev/null 2>&1 ||
    fail "QEMU was not found. $install"
command -v curl >/dev/null 2>&1 || fail 'Install curl and run this command again.'
if command -v sha256sum >/dev/null 2>&1; then
    checksum=sha256sum
elif command -v shasum >/dev/null 2>&1; then
    checksum=shasum
else
    fail 'Install sha256sum or shasum to verify the downloads.'
fi

displays=$(qemu-system-x86_64 -display help) ||
    fail 'Could not query the installed QEMU display backends.'
if ! printf '%s\n' "$displays" | grep -Eq "^[[:space:]]*$display[[:space:]]*$"; then
    fail "QEMU needs the $display graphical display backend. $install"
fi

audio_drivers=$(qemu-system-x86_64 -audiodev help) ||
    fail 'Could not query the installed QEMU audio backends.'
case "$platform" in
    macOS) candidates=coreaudio ;;
    Linux) candidates='pa pipewire alsa' ;;
esac
audio=
for candidate in $candidates; do
    if printf '%s\n' "$audio_drivers" | grep -Eq "^[[:space:]]*$candidate[[:space:]]*$"; then
        audio=$candidate
        break
    fi
done
[ -n "$audio" ] || fail "QEMU needs a host audio playback backend. $install"

release=desktop-preview-20261230-a1baa12
base="https://github.com/asancheza/minik/releases/download/$release"
cache="$cache/$release"
mkdir -p "$cache"
cache=$(cd "$cache" && pwd -P)
download=
trap 'if [ -n "$download" ]; then rm -f "$download"; fi' 0
trap 'exit 130' INT
trap 'exit 143' HUP TERM

digest() {
    if [ "$checksum" = sha256sum ]; then
        value=$(sha256sum "$1") || fail "Could not read $1."
    else
        value=$(shasum -a 256 "$1") || fail "Could not read $1."
    fi
    printf '%s\n' "${value%% *}"
}

fetch() {
    target="$cache/$1"
    expected=$2
    if [ -e "$target" ]; then
        [ "$(digest "$target")" = "$expected" ] ||
            fail "Checksum mismatch in $target. Remove that cached file and retry."
        return
    fi
    printf 'Downloading %s...\n' "$1"
    download=$(mktemp "$cache/.download.XXXXXX")
    curl --fail --location --show-error --proto '=https' --tlsv1.2 \
        --connect-timeout 15 --max-time 300 --retry 2 \
        --output "$download" "$base/$1" ||
        fail "Download failed: $1"
    [ "$(digest "$download")" = "$expected" ] ||
        fail "Checksum mismatch in downloaded $1; refusing to boot."
    mv "$download" "$target"
    download=
}

fetch minik-desktop-a1baa12.iso \
    83bd65ff2ac29c6b553bbcfc193dad52755bf36143fd561bd892c703b2d23d5a
fetch minik-desktop-a1baa12-data.img \
    cfc240c7b81da15204a8322b4d9572c9af83f32060ad7ec2c4a997e1620541bf

session=$(mktemp -d "$cache/session.XXXXXX")
cp "$cache/minik-desktop-a1baa12-data.img" "$session/data.img"
cd "$session"
printf '\nMinik desktop preview on %s (%s), using x86_64 software emulation.\n' "$platform" "$(uname -m)"
printf 'Your private writable disk is kept at: %s/data.img\n' "$session"
printf 'Serial log: %s/serial.log\n' "$session"
printf 'Resize the QEMU window to scale the desktop.\n'
printf 'Audio: AC97 playback through %s; microphone capture disabled.\n' "$audio"
printf 'Network: QEMU NAT, without host shares or forwarded ports. F10 opens the shell; halt shuts down.\n\n'

status=0
qemu-system-x86_64 \
    -machine pc,accel=tcg -cpu qemu64,+nx,+rdrand -smp 2 -m 128M \
    -display "$display,zoom-to-fit=on" -vga std -global VGA.vgamem_mb=32 \
    -audiodev "$audio,id=minikaudio,in.voices=0,out.frequency=48000,out.channels=2,out.format=s16" \
    -device AC97,audiodev=minikaudio \
    -cdrom "$cache/minik-desktop-a1baa12.iso" -boot d \
    -drive file=data.img,format=raw,if=none,id=data,cache=writeback \
    -device virtio-blk-pci,drive=data,disable-modern=on \
    -netdev user,id=net0 -device rtl8139,netdev=net0 \
    -serial file:serial.log -monitor none -no-reboot \
    -device isa-debug-exit,iobase=0xf4,iosize=0x04 || status=$?
case "$status" in
    0|33) exit 0 ;;
    *) fail "QEMU exited with status $status. See $session/serial.log." ;;
esac
