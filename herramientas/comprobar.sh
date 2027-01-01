#!/bin/sh
# Comprueba una o varias crates: formato, clippy, pruebas y documentación, sin un solo aviso.
#
#   herramientas/comprobar.sh css layout     solo esas
#   herramientas/comprobar.sh                todo el espacio de trabajo
#
# Clippy y las pruebas van a la vez, cada uno con su directorio de compilación. FARO_TARGET cambia la carpeta base.
cd "$(dirname "$0")/.." || exit 2
base="${FARO_TARGET:-$PWD/target/comprobar}"
mkdir -p "$base"
if [ $# -eq 0 ]; then que="--workspace"; else que=""; for c in "$@"; do [ "$c" = faro ] && que="$que -p faro" || que="$que -p faro-${c#faro-}"; done; fi
# shellcheck disable=SC2086
(cargo fmt $(echo "$que" | sed 's/--workspace/--all/') -- --check >"$base/fmt.log" 2>&1; echo $? >"$base/fmt.rc") &
# shellcheck disable=SC2086
(CARGO_TARGET_DIR="$base/clippy" cargo clippy -q $que --all-targets -- -D warnings >"$base/clippy.log" 2>&1; echo $? >"$base/clippy.rc") &
# shellcheck disable=SC2086
(CARGO_TARGET_DIR="$base/test" cargo test -q --no-fail-fast $que >"$base/test.log" 2>&1; echo $? >"$base/test.rc"
 CARGO_TARGET_DIR="$base/test" RUSTDOCFLAGS="-D warnings" cargo doc -q --no-deps $que >"$base/doc.log" 2>&1; echo $? >"$base/doc.rc") &
wait
mal=0
for paso in fmt clippy test doc; do
  if [ "$(cat "$base/$paso.rc")" = 0 ]; then echo "bien  $paso"; else echo "MAL   $paso"; tail -n 60 "$base/$paso.log"; mal=1; fi
done
awk '/^test result/ {p+=$4; f+=$6; i+=$8} END {printf "pruebas: %d bien, %d mal, %d ignoradas\n", p, f, i}' "$base/test.log"
exit $mal
