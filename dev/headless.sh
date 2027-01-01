#!/bin/bash
# A GNOME desktop of its own, without a screen, with the extension from this tree in it. It has its own
# settings, bus and home folder, so nothing that happens there reaches the desktop somebody is working on.
#
#   dev/headless.sh start <name> [WxH] [scale] [WxH] [scale]   start it (1920x1080, 1) and wait until it is ready;
#                                                with a second size it has a second screen, on the right
#   dev/headless.sh run <name> <command…>        run something inside and wait for it
#   dev/headless.sh spawn <name> <log> <command…>  start something inside that stays; prints its number
#   dev/headless.sh eval <name> '<javascript>'   run code in GNOME Shell and print what it returns
#   dev/headless.sh shot <name> <file.png>       a picture of the whole desktop
#   dev/headless.sh log <name>                   what GNOME Shell had to say
#   dev/headless.sh stop <name>
#
# Wi-Fi, Bluetooth, power, brightness and the session belong to the computer. A program inside can look at them, but the
# line to the system bus lets no call through that changes something; what it refused is in system.log. Nobody becomes
# administrator either, for the question would show up on the real screen; what was asked for is in pkexec.log.
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/.." && pwd)
what=${1:?start, run, spawn, eval, shot, log or stop}
name=${2:?a name for the desktop}
S=/tmp/smooth-dev/$name
UUID=smooth@alesloa.github.io

# The surroundings of a program inside.
around=(env -u DISPLAY -u GNOME_SETUP_DISPLAY -u SMOOTH_SOCKET -u XDG_ACTIVATION_TOKEN -u DESKTOP_STARTUP_ID
    PATH="$S/bin:$PATH" HOME="$S/home" XDG_RUNTIME_DIR="$S/run" XDG_DATA_HOME="$S/home/.local/share" XDG_CONFIG_HOME="$S/home/.config"
    XDG_CACHE_HOME="$S/home/.cache" XDG_STATE_HOME="$S/home/.local/state" SMOOTH_HOME="$S/home/smooth"
    XDG_CURRENT_DESKTOP=ubuntu:GNOME XDG_SESSION_TYPE=wayland WAYLAND_DISPLAY="smooth-$name"
    DBUS_SESSION_BUS_ADDRESS="unix:path=$S/run/bus" DBUS_SYSTEM_BUS_ADDRESS="unix:path=$S/run/system")
inside() { "${around[@]}" "$@"; }
# What may be asked of the services of the computer.
D=org.freedesktop
looks=($D.DBus.Properties.Get $D.DBus.Properties.GetAll $D.DBus.ObjectManager.GetManagedObjects "$D.DBus.Introspectable.*"
    "$D.DBus.Peer.*" $D.NetworkManager.GetDevices $D.NetworkManager.GetAllDevices $D.NetworkManager.GetPermissions
    $D.NetworkManager.Device.Wireless.GetAllAccessPoints $D.NetworkManager.Settings.ListConnections
    $D.NetworkManager.Settings.Connection.GetSettings $D.UPower.EnumerateDevices $D.UPower.GetDisplayDevice
    $D.login1.Manager.GetSession $D.login1.Manager.GetSessionByPID $D.login1.Manager.GetUser $D.login1.Manager.ListSessions
    $D.login1.Manager.ListInhibitors $D.login1.Manager.CanPowerOff $D.login1.Manager.CanReboot $D.login1.Manager.CanSuspend
    $D.login1.Manager.CanHibernate $D.Accounts.FindUserByName $D.Accounts.FindUserById $D.Accounts.ListCachedUsers)
readonly_bus() {
    local rules=() of m
    for of in $D.NetworkManager $D.UPower $D.UPower.PowerProfiles net.hadess.PowerProfiles org.bluez $D.login1 $D.Accounts \
        $D.hostname1 $D.timedate1 $D.locale1 $D.systemd1 $D.UDisks2; do
        for m in "${looks[@]}"; do rules+=("--call=$of=$m"); done
        rules+=("--broadcast=$of=*")
    done
    stay "$S/system.log" xdg-dbus-proxy unix:path=/run/dbus/system_bus_socket "$S/run/system" --filter --log "${rules[@]}"
    echo $! >"$S/system.pid"
    for _ in $(seq 50); do [ -S "$S/run/system" ] && return; sleep 0.1; done
    echo "no line to the system bus"
    exit 1
}
# Starts something that stays, in a session of its own. It holds on to nothing of the caller's, who would wait
# for it otherwise.
stay() {
    local log=$1
    shift
    setsid "${around[@]}" "$@" >"$log" 2>&1 </dev/null &
}

case $what in
start)
    size=${3:-1920x1080}
    scale=${4:-1}
    second=${5:+--virtual-monitor $5}
    [ -e "$S/pid" ] && kill -0 "$(cat "$S/pid")" 2>/dev/null && { echo "$name is running already"; exit 0; }
    mkdir -p "$S/bin" "$S/run" "$S/home/.local/share/gnome-shell/extensions" "$S/home/.config" "$S/home/smooth"
    chmod 700 "$S/run"
    # 126 is what the real one says when its question is closed.
    printf '#!/bin/sh\necho "$@" >>"%s/pkexec.log"\nexit 126\n' "$S" >"$S/bin/pkexec"
    chmod +x "$S/bin/pkexec"
    # Where the program has been installed, its own one stays.
    own="$S/home/.local/share/gnome-shell/extensions/$UUID"
    [ -d "$own" ] && [ ! -L "$own" ] || ln -sfn "$ROOT/extension" "$own"
    cd "$S/home"
    stay "$S/bus.log" dbus-daemon --session --address="unix:path=$S/run/bus" --nofork --nopidfile
    echo $! >"$S/bus.pid"
    readonly_bus
    for _ in $(seq 50); do [ -S "$S/run/bus" ] && break; sleep 0.1; done
    inside gsettings set org.gnome.shell disable-user-extensions false
    inside gsettings set org.gnome.shell enabled-extensions "['$UUID']"
    inside gsettings set org.gnome.shell welcome-dialog-last-shown-version 99
    inside gsettings set org.gnome.desktop.interface color-scheme prefer-dark
    inside gsettings set org.gnome.desktop.session idle-delay 0
    stay "$S/shell.log" env -u WAYLAND_DISPLAY gnome-shell --headless --unsafe-mode --virtual-monitor "$size" $second --wayland-display "smooth-$name"
    echo $! >"$S/pid"
    for _ in $(seq 100); do grep -q 'smooth: ready' "$S/shell.log" && break; sleep 0.2; done
    grep -q 'smooth: ready' "$S/shell.log" || { echo "the extension did not come up"; tail -30 "$S/shell.log"; exit 1; }
    "$ROOT/dev/headless.sh" eval "$name" 'Main.overview.hide()' >/dev/null
    if [ "$scale" != 1 ] || [ "${6:-1}" != 1 ]; then
        screens=(--logical-monitor --primary --monitor Meta-0 --scale "$scale")
        [ -n "$second" ] && screens+=(--logical-monitor --monitor Meta-1 --scale "${6:-1}" --right-of Meta-0)
        # With the Python of the system: another one that comes first in the path has no GLib.
        inside timeout 10 /usr/bin/python3 "$(command -v gdctl)" set "${screens[@]}" || echo "cannot set the scale to $scale"
    fi
    echo "$name is ready: $S"
    ;;
run)
    shift 2
    inside "$@"
    ;;
spawn)
    log=$(realpath -m "${3:?a file for what it says}")
    shift 3
    stay "$log" "$@"
    echo $!
    ;;
eval)
    inside gdbus call --timeout 20 --session --dest org.gnome.Shell --object-path /org/gnome/Shell --method org.gnome.Shell.Eval "${3:?javascript}"
    ;;
shot)
    out=$(realpath -m "${3:?a file}")
    inside gdbus call --timeout 20 --session --dest org.gnome.Shell.Screenshot --object-path /org/gnome/Shell/Screenshot \
        --method org.gnome.Shell.Screenshot.Screenshot true false "$out"
    ;;
log)
    cat "$S/shell.log"
    ;;
stop)
    for f in pid bus.pid system.pid; do
        [ -e "$S/$f" ] || continue
        # Everything it has started is in a session with its number.
        pkill -TERM -s "$(cat "$S/$f")" 2>/dev/null || true
        # The next one cannot start before this one has let go of its sockets, and it may hang on the way out.
        for _ in $(seq 30); do pgrep -s "$(cat "$S/$f")" >/dev/null || break; sleep 0.1; done
        pkill -KILL -s "$(cat "$S/$f")" 2>/dev/null || true
        rm -f "$S/$f"
    done
    for m in doc gvfs; do fusermount3 -uq "$S/run/$m" 2>/dev/null || true; done
    rm -f "$S/run/bus" "$S/run/system"
    echo "$name has stopped"
    ;;
*)
    sed -n '2,17p' "$0"
    exit 2
    ;;
esac
