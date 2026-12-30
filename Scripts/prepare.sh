#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
export MACOSX_DEPLOYMENT_TARGET=14.0
export PATH="/opt/homebrew/opt/rustup/bin:$HOME/.cargo/bin:$PATH"
mkdir -p Vendor/{lib,Models} .build/Models
revision=0b8ad96c026b90e3d47e20fa2b3d7b0c87a68239
model() {
    local file="Vendor/Models/$1.gz"
    if [[ ! -f "$file" ]]; then
        curl --fail --silent --show-error --location --retry 3 --proto '=https' \
          "https://huggingface.co/TelegramMessenger/TinyASR/resolve/$revision/models/$1.gz" -o "$file.part"
        echo "$2  $file.part" | shasum -a 256 -c -
        mv "$file.part" "$file"
    fi
    echo "$2  $file" | shasum -a 256 -c -
    gzip -dc "$file" > ".build/Models/$1"
}
model en-ru-uk.tzf 5215d4e6c90b9c119f1267862d83833ba5b6ea9c28c5df4ebefe4265e26f2f53
model silero_vad.onnx 4f4fd094f7d05a852d037c5c190c91fd2c0b87047f4f788da63ad7322e7fbc13
cargo build --manifest-path Vendor/tinyasr/Cargo.toml --release --locked --offline --features c-api --target aarch64-apple-darwin
library="Vendor/tinyasr/target/aarch64-apple-darwin/release/libtinyasr.a"
if ! cmp -s "$library" Vendor/lib/libtinyasr.a; then
    cp "$library" Vendor/lib/
fi
