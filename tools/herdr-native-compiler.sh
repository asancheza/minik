#!/bin/sh
set -eu
compiler=$1
shift
case "$compiler" in
    */clippy-driver)
        case "$1" in
            */rustc) shift ;;
            *) echo "native Clippy wrapper expected the actual rustc path" >&2; exit 2 ;;
        esac
        ;;
esac
exec "$compiler" --sysroot "${MINIK_SYSROOT:?Set MINIK_SYSROOT to the prepared native sysroot}" "$@"
