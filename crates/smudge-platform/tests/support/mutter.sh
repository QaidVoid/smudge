#!/bin/sh
# Unpacks the second compositor of the window system tests into a new directory
# and prints the program that starts it. It needs docker or podman to fetch the
# files, and bwrap and the directory to run them.
#
# usage: mutter.sh <directory>
set -eu

image=docker.io/library/alpine@sha256:deacde40308b959536d03736c06b3d40e090189155a25fe244ec5c606cf9dc2e
version=51.2

mkdir "$1"
root=$(cd "$1" && pwd)
engine=$(command -v docker || command -v podman)
"$engine" run --rm "$image" sh -c "
  mkdir /root/fs
  apk add --quiet --no-cache --no-scripts --root /root/fs --initdb \
    --keys-dir /etc/apk/keys --repositories-file /etc/apk/repositories \
    'mutter=~$version' >&2
  LD_LIBRARY_PATH=/root/fs/lib:/root/fs/usr/lib \
    /root/fs/usr/bin/glib-compile-schemas /root/fs/usr/share/glib-2.0/schemas >&2
  tar -C /root/fs -c etc lib usr/bin/mutter usr/lib usr/share/X11 \
    usr/share/glib-2.0 usr/share/xkeyboard-config-2
" | tar -C "$root" -x

cat > "$root/mutter" <<RUN
#!/bin/sh
exec bwrap --unshare-pid --die-with-parent --dev /dev --proc /proc \\
  --ro-bind "$root/usr" /usr --ro-bind "$root/lib" /lib --ro-bind "$root/etc" /etc \\
  --bind "\$XDG_RUNTIME_DIR" "\$XDG_RUNTIME_DIR" \\
  --setenv DBUS_SYSTEM_BUS_ADDRESS "\$DBUS_SESSION_BUS_ADDRESS" \\
  --setenv GSETTINGS_BACKEND memory \\
  /usr/bin/mutter "\$@"
RUN
chmod +x "$root/mutter"
echo "$root/mutter"
