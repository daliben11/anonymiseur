#!/bin/bash
# Télécharge le modèle de détection (environ 295 Mo) dans modeles/. Version figée.
# Source : https://huggingface.co/bardsai/eu-pii-anonimization-multilang (Apache-2.0)
set -euo pipefail
NOM=eu-pii-anonimization-multilang
VERSION=ce15d8ff8bf2161ab0c04f3346ff951f5dae72d4
SOMME=8c9f555c743ed14eb7e505ff9d9c7785775a1671fd14031af33f424de8bd0e7b
D="$(cd "$(dirname "$0")/.." && pwd)/modeles/$NOM"
mkdir -p "$D/onnx"
for f in config.json tokenizer.json onnx/model_quantized.onnx; do
  [ -s "$D/$f" ] && { echo "déjà présent : $f"; continue; }
  curl -fL --progress-bar -o "$D/$f.partiel" "https://huggingface.co/bardsai/$NOM/resolve/$VERSION/$f"
  mv "$D/$f.partiel" "$D/$f"
done
if command -v sha256sum >/dev/null; then LU=$(sha256sum "$D/onnx/model_quantized.onnx"); else LU=$(shasum -a 256 "$D/onnx/model_quantized.onnx"); fi
[ "${LU%% *}" = "$SOMME" ] || { echo "Somme de contrôle incorrecte : $D/onnx/model_quantized.onnx" >&2; exit 1; }
echo "Modèle prêt : $D"
