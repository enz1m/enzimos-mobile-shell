#!/bin/sh
# Regenerates data/*.dict from the AOSP LatinIME word lists and Tatoeba sentences.
#
#   ./build-dicts.sh <work dir>            # downloads into <work dir>, then builds
#   ./build-dicts.sh <work dir> --offline  # reuses the files already there
#
# Needs curl, base64 and bunzip2. The downloads are only parsed, never run.
set -eu
work=${1:?usage: build-dicts.sh <work dir> [--offline]}
offline=${2:-}
here=$(cd "$(dirname "$0")" && pwd)
aosp=https://android.googlesource.com/platform/packages/inputmethods/LatinIME/+/refs/heads/main/dictionaries
tatoeba=https://downloads.tatoeba.org/exports/per_language

# our code : AOSP word list : Tatoeba language
langs="en:en:eng de:de:deu fr:fr:fra es:es:spa it:it:ita pt_BR:pt_BR:por pt_PT:pt_PT:por
nl:nl:nld sv:sv:swe da:da:dan nb:nb:nob fi:fi:fin pl:pl:pol cs:cs:ces ru:ru:rus el:el:ell
tr:tr:tur ro:ro:ron hr:hr:hrv lt:lt:lit lv:lv:lvs sl:sl:slv sr:sr:srp he:iw:heb"

mkdir -p "$work/aosp" "$work/tatoeba"
if [ "$offline" != "--offline" ]; then
    for l in $langs; do
        a=$(echo "$l" | cut -d: -f2)
        t=$(echo "$l" | cut -d: -f3)
        [ -s "$work/aosp/$a.gz" ] || curl -sf "$aosp/${a}_wordlist.combined.gz?format=TEXT" | base64 -d > "$work/aosp/$a.gz"
        if [ ! -s "$work/tatoeba/$t.tsv" ]; then
            curl -sf -o "$work/tatoeba/$t.tsv.bz2" "$tatoeba/$t/${t}_sentences.tsv.bz2"
            bunzip2 -f "$work/tatoeba/$t.tsv.bz2"
        fi
    done
fi

cd "$here/../.."
cargo build --release -p shell-keyboard --example build_dict
for l in $langs; do
    c=$(echo "$l" | cut -d: -f1)
    a=$(echo "$l" | cut -d: -f2)
    t=$(echo "$l" | cut -d: -f3)
    ./target/release/examples/build_dict --wordlist "$work/aosp/$a.gz" --locale "$c" \
        --out "$here/data/$c.dict" --sentences "$work/tatoeba/$t.tsv"
done

# languages without an AOSP list: the word list comes from the sentences (tatoeba-wordlist.py)
for l in hu:hun:Magyar uk:ukr:Українська; do
    c=$(echo "$l" | cut -d: -f1)
    t=$(echo "$l" | cut -d: -f2)
    d=$(echo "$l" | cut -d: -f3)
    if [ "$offline" != "--offline" ] && [ ! -s "$work/tatoeba/$t.tsv" ]; then
        curl -sf -o "$work/tatoeba/$t.tsv.bz2" "$tatoeba/$t/${t}_sentences.tsv.bz2"
        bunzip2 -f "$work/tatoeba/$t.tsv.bz2"
    fi
    python3 "$here/tatoeba-wordlist.py" "$work/tatoeba/$t.tsv" "$c" "$d" "$work/$c-tatoeba.gz"
    ./target/release/examples/build_dict --wordlist "$work/$c-tatoeba.gz" --locale "$c" \
        --out "$here/data/$c.dict" --sentences "$work/tatoeba/$t.tsv"
done
