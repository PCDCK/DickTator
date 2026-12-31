# Разработка · Contributing

**Русский** · [English](#english)

## Windows x64

Для сборки на Windows x64 установи PowerShell 7, Rust через rustup и Visual Studio Build Tools с компонентами «Разработка классических приложений на C++» и Windows SDK. Команды ниже выполняются в PowerShell из корня проекта. Для первой сборки нужен интернет. Версии библиотек зафиксированы в [Cargo.lock](Windows/Cargo.lock), ревизия и SHA-256 весов распознавания в [Models.lock](Resources/Models.lock), файлы перевода в [Translations.lock](Resources/Translations.lock).

On Windows x64, install PowerShell 7, rustup and Visual Studio Build Tools with Desktop development with C++ and a Windows SDK. Run these commands at the repository root. Only the initial dependency and model downloads require internet access.

```powershell
$env:RUSTUP_TOOLCHAIN = "1.101.0-x86_64-pc-windows-msvc"
rustup toolchain install $env:RUSTUP_TOOLCHAIN --profile minimal --component rustfmt,clippy
./Windows/Build.ps1
cargo fmt --manifest-path Windows/Cargo.toml --check
cargo clippy --manifest-path Windows/Cargo.toml --release --locked --all-targets --no-deps -- -D warnings
```

`./Windows/Build.ps1 -PrepareOnly` только загружает и проверяет модели. Полная сборка запускает тесты, проверяет распознавание на тишине и перевод в обе стороны и кладёт ZIP с контрольной суммой в `.build/windows`. Для скачанного архива укажи путь к нему в `$zip` и положи файл `.sha256` рядом.

Use `-PrepareOnly` to prepare the models. The full build runs release tests, checks speech on silence and translates in both directions and produces the ZIP and checksum. To verify a download, point `$zip` at the archive and keep the checksum file alongside it.

```powershell
$zip = ".build/windows/DickTator-windows-x64.zip"
$expected = (Get-Content "$zip.sha256").Split(" ")[0]
if ((Get-FileHash $zip -Algorithm SHA256).Hash -ne $expected) { throw "ZIP checksum mismatch" }
$dir = Join-Path $env:TEMP ([guid]::NewGuid().ToString())
Expand-Archive $zip -DestinationPath $dir
$test = Start-Process "$dir/DickTator.exe" -ArgumentList "--self-test" -Wait -PassThru
if ($test.ExitCode -ne 0) { throw "Self-test failed" }
```

[Проверки Windows](TESTING.md#windows-x64) · [Windows quick start](Windows/README.txt)

## Сборка на Mac

Приложение рассчитано на macOS 14+ и Apple silicon. Для сборки используй Xcode с macOS 26 SDK и инструментами командной строки, Swift 6 и Rust 1.101.0 с поддержкой edition 2024 и цели `aarch64-apple-darwin`. Работай в нативном терминале. Проверь, что доступны `swift` и `cargo`.

```sh
git clone https://github.com/elaylama/DickTator.git
cd DickTator
./Build.command
open ./DickTator.app
```

Скрипт соберёт общее ядро из `Shared`, загрузит модели распознавания и VAD Telegram Messenger, шесть архивов Firefox Translations для RU ⇄ EN, проверит SHA-256 и соберёт локально подписанный пакет. Архивы кешируются в `Vendor/Models`. Чтобы открыть проект в Xcode, сначала выполни `./Scripts/prepare.sh`, затем открой [Package.swift](Package.swift). Перед заменой локальной копии заверши приложение через меню.

### Общее ядро

Выполни из корня проекта после `./Scripts/prepare.sh`. Проверки с `--include-ignored` здесь относятся только к общему ядру. В клиенте Windows отдельные тесты используют настоящие звуковые устройства.

```sh
cargo fmt --manifest-path Shared/Cargo.toml --check
cargo test --manifest-path Shared/Cargo.toml --all-features --release --locked --offline -- --include-ignored
cargo clippy --manifest-path Shared/Cargo.toml --all-targets --all-features --locked --offline --no-deps -- -D warnings
swift test -c release
./Scripts/check-ui.sh
```

Для проверки со звуком без микрофона используй [синтетические примеры](TESTING.md#проверка-студии). При изменении зависимостей синхронизируй оба `Cargo.lock` и выполни `python3 Scripts/rust-notices.py`. Сверь лицензии с поставляемыми файлами. Модели, сгенерированные WAV и результаты проверок остаются вне Git.

## Изменения

- Создай отдельную ветку от актуальной `main`. Для внешнего вклада используй форк. Все обновления проходят через pull request в `main`.
- Опиши, что меняется и как воспроизвести результат. Проверь `swift test -c release` после подготовки зависимостей. При изменениях интерфейса запусти `./Scripts/check-ui.sh`. Для оптимизаций укажи результаты до и после в одинаковых условиях.
- Включай только нужные файлы. Используй синтетические данные и пустые тестовые документы. Исключи записи речи, переписку, личные пути, ключи подписи и журналы. Проверь почту автора и коммитера до отправки. Для приватности можно использовать GitHub noreply.
- При изменении поведения обнови обе версии README и соответствующие разделы [архитектуры](ARCHITECTURE.md) и [проверок](TESTING.md). Сохрани ручную отправку сообщений и защиту от повторной вставки.

## Выпуск

Проверь номера выпуска командой `python3 Scripts/check-version.py`. Для предварительного выпуска укажи версию в `Windows/Cargo.toml`, `Shared/Cargo.toml`, файлах блокировки, ресурсах Windows, `Resources/Info.plist`, NOTICE и инструкциях. Для macOS номер preview хранится отдельно в `DickTatorPreview`. Используй один проверенный коммит для двух платформ и один тег вида `v0.5.0-preview.1`. В черновик GitHub Release добавь оба файла Windows из `.build/windows` и оба файла macOS из `.build/release-package`. Перед публикацией проверь контрольные суммы и установи флаг pre-release. Обозначь статус подписи каждой сборки. Не заменяй уже опубликованные файлы под тем же тегом.

Для стабильной версии удали `DickTatorPreview` из Info.plist, убери суффикс preview из версии и проверь правила обновления на Mac.

Для каждого стабильного выпуска увеличивай CFBundleShortVersionString и CFBundleVersion в Resources/Info.plist. Обновляй NOTICE и обе инструкции. Тег должен совпадать с короткой версией с префиксом v, например v0.3 или v0.3.1. Сначала загрузи оба файла в черновик, затем опубликуй его как последний стабильный релиз. Проверь digest SHA-256 и размер DMG в GitHub API и выполни [проверку обновления](TESTING.md#проверка-обновлений). Для проверки в приложении нужен новый номер версии и полноценный релиз. Переиздание того же тега и отдельный коммит в main не подходят.

Команды в конце страницы собирают DMG в `.build/release-package` без замены рабочей копии. Для упаковки нужен Python 3 с venv. При сборке DMG Cargo сокращает пути в диагностике Rust. Если в исполняемом файле остаётся путь к папке сборки или домашнему каталогу, упаковка останавливается. Скрипт проверяет образ, подпись, содержимое и ссылку на «Программы». После слияния собери релиз из чистого состояния `main`, привяжи тег версии к проверенному коммиту и прикрепи `DickTator.dmg` и `DickTator.dmg.sha256` к GitHub Release. Сохрани эти имена для постоянных ссылок. Скачай опубликованный образ и сверь SHA-256.

## English

See [Windows x64](#windows-x64) above for the Windows build and verification steps.

The app runs on Apple silicon with macOS 14 or newer. Build in a native shell with Xcode, the macOS 26 SDK, command-line tools, Swift 6 and Rust 1.101.0 supporting edition 2024 and the `aarch64-apple-darwin` target. The [Mac build](#сборка-на-mac) verifies pinned speech, VAD and translation models, caches them in `Vendor/Models` and creates a locally signed app. Quit the app before replacing it. For Xcode, run `./Scripts/prepare.sh` before opening [Package.swift](Package.swift).

Follow [the shared core checks](#общее-ядро) after preparing assets. On macOS, `./Scripts/check-speech.sh` adds local synthetic voices, optional multitrack import checks with FFmpeg, native UI checks and a three-source recording. Keep both Cargo lockfiles and `python3 Scripts/rust-notices.py` output in sync when changing dependencies.

Start a branch from current `main`, using a fork for external contributions. Submit changes by pull request. Describe the behavior, include reproduction steps and run `swift test -c release` after preparing the dependencies. For UI changes run `./Scripts/check-ui.sh`. For performance changes include comparable before and after results. Update both READMEs and relevant technical documentation. Keep message sending manual and prevent duplicate insertion.

Use synthetic data and blank test documents. Exclude recordings, messages, personal paths, signing credentials and logs. Check the author and committer addresses before pushing. Use GitHub noreply for privacy.

For a preview, use the same tested commit for the Windows ZIP, Mac DMG and both checksum files. Mark the release as a prerelease and describe signing status. Keep the numeric preview identifier in `DickTatorPreview` until the stable build.

Run `python3 Scripts/check-version.py` to check both clients before packaging. For a macOS release, use a clean checkout of the merged commit on `main` and Python 3 with venv. Cargo trims paths in Rust diagnostics for DMG builds. Packaging stops if the executable contains the build directory or home directory. The script builds a separate copy, verifies the image, signature, contents and Applications link, then writes both assets to `.build/release-package`. Tag the tested commit, upload `DickTator.dmg` and `DickTator.dmg.sha256` to GitHub Releases and verify a fresh download. Keep both names stable for the README links.

Increment CFBundleShortVersionString and CFBundleVersion for every stable release. Use the short version with a v prefix as the Git tag, for example v0.3.1. Upload both assets before publishing the latest stable release. Check GitHub’s SHA-256 digest and size against the DMG and run the [update test](TESTING.md#проверка-обновлений). Commits and reusing a tag do not trigger updates.

### DMG

```sh
python3 -m venv .build/dmg-env
.build/dmg-env/bin/python -m pip install dmgbuild==2.0.0
./Scripts/build-dmg.sh
```
