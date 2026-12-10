#!/bin/sh
# Fuzzing des entrées réseau de Veldra Mesh (cargo-fuzz, libFuzzer), sous
# Linux. Cibles : fuzz/fuzz_targets/. Durée par cible : DUREE secondes
# (60 par défaut, 1200 si NUIT=true). Le corpus grandit dans CORPUS
# (gardé entre deux nuits si le dossier persiste ; sinon fuzz/corpus).
# Un plantage fait échouer le script ; l'entrée fautive est copiée dans
# fuzz/artifacts/<cible>/ et affichée en hexadécimal pour la rejouer :
#   cargo +nightly fuzz run <cible> fuzz/artifacts/<cible>/<fichier>
set -eu
cd "$(dirname "$0")/../.."

if [ "${NUIT:-false}" = "true" ]; then DUREE="${DUREE:-1200}"; else DUREE="${DUREE:-60}"; fi
CORPUS="${CORPUS:-${HOME}/.cache/veldra-fuzz-corpus}"

command -v rustup > /dev/null || { echo "rustup manquant"; exit 1; }
rustup toolchain list | grep -q '^nightly' || rustup toolchain install nightly --profile minimal
command -v cargo-fuzz > /dev/null || cargo install --locked cargo-fuzz

cibles=$(cd fuzz && cargo +nightly fuzz list)
echec=""
for cible in $cibles; do
    mkdir -p "$CORPUS/$cible"
    # Graines du dépôt ajoutées au corpus gardé.
    cp -n fuzz/corpus/"$cible"/graine-* "$CORPUS/$cible/" 2>/dev/null || true
    echo "=== $cible ($DUREE s)"
    if ! (cd fuzz && cargo +nightly fuzz run "$cible" "$CORPUS/$cible" -- \
            -max_total_time="$DUREE" -rss_limit_mb=1024 -timeout=10 -print_final_stats=1); then
        echo "  ÉCHEC  $cible"
        for f in fuzz/artifacts/"$cible"/*; do
            [ -f "$f" ] && { echo "  entrée : $f"; od -An -tx1 "$f" | head -20; }
        done
        echec="$echec $cible"
    fi
done
if [ -n "$echec" ]; then echo "Plantages :$echec"; exit 1; fi
echo "Fuzzing vert ($DUREE s par cible)."
