#!/usr/bin/env bash
# Sustituye en la release «ultima» el ejecutable de un sistema y su .json, que es lo que mira DOCFiles para saber si hay una compilación nueva.
#
#   herramientas/publicar.sh <archivo> <linux|windows>
#
# Necesita GH_TOKEN con permiso de escritura. Lo usa el último paso de .github/workflows/compilar.yml.
set -euo pipefail
archivo="$1"; plataforma="$2"
json="$(dirname "$archivo")/DOCFiles-$plataforma.json"
cat > "$json" <<FIN
{
  "plataforma": "$plataforma",
  "version": "$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)",
  "compilacion": $GITHUB_RUN_NUMBER,
  "commit": "${GITHUB_SHA:0:7}",
  "fecha": "$(date -u +%Y-%m-%dT%H:%M:%SZ)",
  "archivo": "$(basename "$archivo")",
  "tamano": $(wc -c < "$archivo" | tr -d ' '),
  "sha256": "$(sha256sum "$archivo" | cut -d' ' -f1)"
}
FIN
cat "$json"
[ -n "${SOLO_JSON:-}" ] && exit 0

if ! gh release view ultima >/dev/null 2>&1; then
  gh release create ultima --title "Última versión" --latest --target "$GITHUB_SHA" \
    --notes "Siempre la última versión de DOCFiles para cada sistema: cada una sustituye a la anterior. El programa mira aquí si hay una nueva. La primera vez, en Windows descarga DOCFiles-windows.zip, y en Linux DOCFiles-linux." \
    || sleep 5
fi
# Primero el ejecutable: el .json no debe anunciar algo que aún no está.
gh release upload ultima "$archivo" --clobber
gh release upload ultima "$json" --clobber
