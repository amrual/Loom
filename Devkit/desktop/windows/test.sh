#!/usr/bin/env bash
set -euo pipefail
unset CDPATH
cd "$(dirname "$0")/.."
here=$(pwd -W)
export LOOM_HOST_LIBRARY="${LOOM_HOST_LIBRARY:-$here/../gpui/target/release}"
library=$(cd "$LOOM_HOST_LIBRARY" && pwd)
export PATH="$library:$PATH"
export MSYS2_ARG_CONV_EXCL="/STACK:;/MANIFEST:;/MANIFESTINPUT:"
exec swift test "$@" -Xlinker /STACK:8388608 -Xlinker /MANIFEST:EMBED -Xlinker "/MANIFESTINPUT:$here/windows/Tests.manifest"
