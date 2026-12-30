# TinyASR

This directory contains the Rust sources and C headers used by DickTator. See the [original project and documentation](https://github.com/dkaraush/tinyasr/tree/c2e03f26442ab2e4b9e14c3919a85eede2f86d84) and [Telegram Messenger’s model repository](https://huggingface.co/TelegramMessenger/TinyASR/tree/0b8ad96c026b90e3d47e20fa2b3d7b0c87a68239).

DickTator includes a local Cargo lockfile, a shortened README and a relative path for an optional test fixture in `src/tinypar.rs`. The app builds the library with the `c-api` feature. [The build script](../../Scripts/prepare.sh) verifies both model downloads against pinned SHA-256 checksums.

TinyASR and its speech recognition model are distributed under the [Apache License 2.0](LICENSE). Training data includes [YODAS v3](https://huggingface.co/datasets/espnet/yodas3) by ESPnet under [CC BY 3.0](https://creativecommons.org/licenses/by/3.0/). See the dataset card for per-source attribution. Voice activity detection uses [Silero VAD](https://github.com/snakers4/silero-vad) under the [MIT License](../../Resources/Licenses/Silero-MIT.txt).
