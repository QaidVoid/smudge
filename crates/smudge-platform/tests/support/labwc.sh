#!/bin/sh
# Unpacks the compositor of the window system tests into a new directory and
# prints the program that starts it. It needs docker or podman to fetch the
# files, and nothing but the directory to run them.
#
# usage: labwc.sh <directory>
set -eu

image=docker.io/library/alpine@sha256:deacde40308b959536d03736c06b3d40e090189155a25fe244ec5c606cf9dc2e
version=0.20.3

mkdir "$1"
root=$(cd "$1" && pwd)
engine=$(command -v docker || command -v podman)
"$engine" run --rm "$image" sh -c "
  mkdir /root/fs
  apk add --quiet --no-cache --no-scripts --root /root/fs --initdb \
    --keys-dir /etc/apk/keys --repositories-file /etc/apk/repositories \
    'labwc=~$version' >&2
  tar -C /root/fs -c lib usr/bin/labwc usr/lib usr/share/X11 usr/share/xkeyboard-config-2
" | tar -C "$root" -x

cat > "$root/labwc" <<RUN
#!/bin/sh
export XKB_CONFIG_ROOT="$root/usr/share/X11/xkb"
export GBM_BACKENDS_PATH="$root/usr/lib/gbm" LIBGL_DRIVERS_PATH="$root/usr/lib/dri"
exec "$root"/lib/ld-musl-*.so.1 --library-path "$root/lib:$root/usr/lib" "$root/usr/bin/labwc" "\$@"
RUN
chmod +x "$root/labwc"
echo "$root/labwc"
