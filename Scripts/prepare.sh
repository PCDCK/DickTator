#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
export MACOSX_DEPLOYMENT_TARGET=14.0
export PATH="/opt/homebrew/opt/rustup/bin:$HOME/.cargo/bin:$PATH"
mkdir -p Vendor/{lib,Models} .build/Models
model() {
    local file="Vendor/Models/$1.gz"
    if [[ ! -f "$file" ]]; then
        curl --fail --silent --show-error --location --retry 3 --proto '=https' \
          "https://huggingface.co/TelegramMessenger/TinyASR/resolve/$revision/models/$1.gz" -o "$file.part"
        echo "$2  $file.part" | shasum -a 256 -c -
        mv "$file.part" "$file"
    fi
    echo "$2  $file" | shasum -a 256 -c -
    gzip -dc "$file" > ".build/Models/$1.part"
    echo "$3  .build/Models/$1.part" | shasum -a 256 -c -
    mv ".build/Models/$1.part" ".build/Models/$1"
}
{
    read -r revision
    while read -r name archive_sha model_sha; do
        model "$name" "$archive_sha" "$model_sha"
    done
} < Resources/Models.lock
cargo build --manifest-path Vendor/tinyasr/Cargo.toml --release --locked --offline --features c-api --target aarch64-apple-darwin
library="Vendor/tinyasr/target/aarch64-apple-darwin/release/libtinyasr.a"
if ! cmp -s "$library" Vendor/lib/libtinyasr.a; then
    cp "$library" Vendor/lib/
fi
